//! TOTP two-factor authentication and recovery codes.

use std::time::{SystemTime, UNIX_EPOCH};

use hmac::{Hmac, Mac};
use rand::{Rng, RngCore};
use sha1::Sha1;
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;

use crate::config::FortifyConfig;
use crate::error::FortifyError;
use crate::event::{RecoveryCodeUsed, TwoFactorDisabled, TwoFactorEnabled};

type HmacSha1 = Hmac<Sha1>;

/// Seconds in one TOTP step (RFC 6238).
pub const TOTP_PERIOD_SECONDS: u64 = 30;
/// Digits in a TOTP code.
pub const TOTP_DIGITS: u32 = 6;
/// Random bytes in a new TOTP secret: 160 bits, the RFC 4226
/// recommendation.
pub const SECRET_BYTES: usize = 20;

const BASE32: &[u8; 32] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";
const RECOVERY_ALPHABET: &[u8] = b"abcdefghjkmnpqrstuvwxyz23456789";

/// A TOTP secret and the codes it produces.
///
/// The secret is the shared key an authenticator app holds. It is
/// shown once, inside the enrollment URI, and stored encrypted; see
/// [`StoredTwoFactor`]. `Debug` is redacted so a secret cannot leak
/// into a log line by accident.
#[derive(Clone, PartialEq, Eq)]
pub struct TotpSecret(String);

impl std::fmt::Debug for TotpSecret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("TotpSecret(redacted)")
    }
}

impl TotpSecret {
    /// Generate a fresh secret from the operating system CSPRNG.
    #[must_use]
    pub fn generate() -> Self {
        let mut bytes = [0u8; SECRET_BYTES];
        rand::rng().fill_bytes(&mut bytes);
        Self(base32_encode(&bytes))
    }

    /// Parse a base32 secret, as an authenticator app or a stored
    /// enrollment holds it. Spaces and hyphens are ignored and case
    /// does not matter; anything else is refused, and a secret
    /// shorter than 128 bits is refused as too weak to enroll.
    ///
    /// # Errors
    ///
    /// [`FortifyError::InvalidInput`] when the secret is malformed
    /// or too short. The message never echoes it.
    pub fn parse(secret: &str) -> Result<Self, FortifyError> {
        if secret.len() > 256 {
            return Err(FortifyError::InvalidInput(
                "the two-factor secret is invalid".to_owned(),
            ));
        }
        // ASCII only, checked before case folding: Unicode
        // uppercase maps look-alikes (e.g. `ſ` to `S`) onto the
        // base32 alphabet, giving one secret many spellings.
        if !secret.is_ascii() {
            return Err(FortifyError::InvalidInput(
                "the two-factor secret is invalid".to_owned(),
            ));
        }
        let cleaned: String = secret
            .chars()
            .filter(|c| !c.is_whitespace() && *c != '-')
            .collect::<String>()
            .to_ascii_uppercase();
        let bytes = base32_decode(&cleaned).ok_or_else(|| {
            FortifyError::InvalidInput("the two-factor secret is invalid".to_owned())
        })?;
        if bytes.len() < 16 {
            return Err(FortifyError::InvalidInput(
                "the two-factor secret is too short".to_owned(),
            ));
        }
        Ok(Self(base32_encode(&bytes)))
    }

    /// The base32 secret, for the enrollment URI and for encryption
    /// at rest. Treat it as a password: never log it, never send it
    /// anywhere except the enrolling user's own screen once.
    #[must_use]
    pub fn expose(&self) -> &str {
        &self.0
    }

    /// The code for one 30-second counter value.
    #[must_use]
    pub fn code_at_counter(&self, counter: u64) -> String {
        let key = base32_decode(&self.0).unwrap_or_default();
        hotp(&key, counter, TOTP_DIGITS)
    }

    /// The code for a Unix timestamp.
    #[must_use]
    pub fn code_at(&self, unix_seconds: u64) -> String {
        self.code_at_counter(unix_seconds / TOTP_PERIOD_SECONDS)
    }

    /// Check `code` at `unix_seconds`, allowing `window` steps of
    /// clock drift either side, and return the counter the code
    /// matched. Persist that counter and pass it back as
    /// `last_counter` next time: a code at or before it is a replay
    /// and is refused even inside its validity window.
    ///
    /// Comparison is constant-time over the normalized code, and a
    /// code that is not exactly six digits is refused without
    /// revealing which step, if any, it was close to.
    #[must_use]
    pub fn verify(
        &self,
        code: &str,
        unix_seconds: u64,
        window: u64,
        last_counter: Option<u64>,
    ) -> Option<u64> {
        let code = code.trim();
        if code.len() != TOTP_DIGITS as usize || !code.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        let window = window.min(2);
        let current = unix_seconds / TOTP_PERIOD_SECONDS;
        let mut matched = None;
        for offset in 0..=window.saturating_mul(2) {
            let counter = if offset <= window {
                current.checked_sub(window - offset)
            } else {
                current.checked_add(offset - window)
            };
            let Some(counter) = counter else { continue };
            if last_counter.is_some_and(|last| counter <= last) {
                continue;
            }
            let expected = self.code_at_counter(counter);
            if bool::from(expected.as_bytes().ct_eq(code.as_bytes())) {
                matched = Some(counter);
            }
        }
        matched
    }

    /// The `otpauth://` URI an authenticator app scans, with the
    /// issuer and account percent-encoded so neither can break out
    /// of its URI component.
    #[must_use]
    pub fn otpauth_uri(&self, issuer: &str, account: &str) -> String {
        format!(
            "otpauth://totp/{}:{}?secret={}&issuer={}&algorithm=SHA1&digits={}&period={}",
            percent_encode(issuer),
            percent_encode(account),
            self.0,
            percent_encode(issuer),
            TOTP_DIGITS,
            TOTP_PERIOD_SECONDS
        )
    }
}

/// Single-use recovery codes: generation, hashing, and spending.
///
/// Plaintext codes are shown to the user once at enrollment. Only
/// SHA-256 hashes are stored, each code works once, and spending one
/// returns the hashes that remain so the application persists the
/// shorter list in the same write that records the login.
pub struct RecoveryCodes;

impl RecoveryCodes {
    /// Generate `count` fresh codes in `xxxxxx-xxxxxx` form, from an
    /// alphabet with no look-alike characters.
    #[must_use]
    pub fn generate(count: usize) -> Vec<String> {
        // Bounded: an enrollment issues a handful of codes (the
        // config caps it at 32); a huge count is a bug or an
        // allocation attack, never a real request.
        let count = count.min(64);
        let mut rng = rand::rng();
        (0..count)
            .map(|_| {
                let pick = |rng: &mut rand::rngs::ThreadRng| {
                    RECOVERY_ALPHABET[rng.random_range(0..RECOVERY_ALPHABET.len())] as char
                };
                let left: String = (0..6).map(|_| pick(&mut rng)).collect();
                let right: String = (0..6).map(|_| pick(&mut rng)).collect();
                format!("{left}-{right}")
            })
            .collect()
    }

    /// The stored form of one code: its SHA-256 hash in hex, over
    /// the normalized code, so case and the hyphen do not matter
    /// when the user types it back.
    #[must_use]
    pub fn hash(code: &str) -> String {
        // A typed code is a dozen characters. Anything far longer
        // hashes to a sentinel that matches no issued code,
        // instead of normalizing an unbounded attacker string
        // (padding a real code with punctuation must not spend
        // it).
        if code.len() > 64 {
            return hex(&Sha256::digest(b"fortify:oversized-recovery-code"));
        }
        hex(&Sha256::digest(normalize_recovery_code(code).as_bytes()))
    }

    /// The stored form of a set of codes.
    #[must_use]
    pub fn hash_all(codes: &[String]) -> Vec<String> {
        codes.iter().map(|code| Self::hash(code)).collect()
    }

    /// Spend `code` against the stored `hashes`. On a match, returns
    /// the hashes that remain; the spent code never works again.
    /// Every stored hash is compared in constant time, match or not,
    /// so timing does not reveal which code was close.
    #[must_use]
    pub fn spend(hashes: &[String], code: &str) -> Option<Vec<String>> {
        if hashes.len() > 64 {
            return None;
        }
        let candidate = Self::hash(code);
        let mut found = None;
        for (index, stored) in hashes.iter().enumerate() {
            if stored.len() == candidate.len()
                && bool::from(stored.as_bytes().ct_eq(candidate.as_bytes()))
            {
                found = Some(index);
            }
        }
        found.map(|index| {
            hashes
                .iter()
                .enumerate()
                .filter(|(i, _)| *i != index)
                .map(|(_, hash)| hash.clone())
                .collect()
        })
    }
}

fn normalize_recovery_code(code: &str) -> String {
    code.chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .collect::<String>()
        .to_lowercase()
}

/// What the application stores for one user's two-factor enrollment.
///
/// The secret is encrypted with the application key through the
/// framework's `crypt` module, recovery codes are hashes, and
/// `last_counter` is the replay guard. Store this as columns or as
/// one JSON value; [`to_json`](Self::to_json) and
/// [`from_json`](Self::from_json) cover the JSON shape. An enrollment
/// is not active until [`confirm`](Self::confirm) succeeds with a
/// code from the user's authenticator, so a half-finished enrollment
/// never locks anyone out.
#[derive(Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct StoredTwoFactor {
    /// The TOTP secret, encrypted with the application key.
    pub encrypted_secret: String,
    /// SHA-256 hashes of the unspent recovery codes.
    pub recovery_hashes: Vec<String>,
    /// Whether enrollment was confirmed with a valid code.
    pub confirmed: bool,
    /// The newest TOTP counter already accepted, for replay refusal.
    pub last_counter: Option<u64>,
}

impl std::fmt::Debug for StoredTwoFactor {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // Neither the encrypted secret nor the recovery hashes
        // belong in a log line: the hashes are offline-brute-
        // forceable at recovery-code entropy.
        f.debug_struct("StoredTwoFactor")
            .field("encrypted_secret", &"[redacted]")
            .field("recovery_hashes", &self.recovery_hashes.len())
            .field("confirmed", &self.confirmed)
            .field("last_counter", &self.last_counter)
            .finish()
    }
}

/// A fresh enrollment to show the user once: the URI to scan and the
/// recovery codes to save. The stored form rides along for the
/// application to persist; the plaintext secret exists only inside
/// `otpauth_uri`.
pub struct Enrollment {
    /// The `otpauth://` URI for the authenticator app.
    pub otpauth_uri: String,
    /// The plaintext recovery codes. Show once, then forget them.
    pub recovery_codes: Vec<String>,
    /// What to store, unconfirmed until the user proves the app works.
    pub stored: StoredTwoFactor,
}

impl std::fmt::Debug for Enrollment {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Enrollment")
            .field("recovery_codes", &self.recovery_codes.len())
            .field("confirmed", &self.stored.confirmed)
            .finish_non_exhaustive()
    }
}

/// Two-factor enrollment, confirmation, challenge, and removal.
#[derive(Clone)]
pub struct TwoFactor {
    config: FortifyConfig,
}

impl TwoFactor {
    /// Build from configuration.
    #[must_use]
    pub fn new(config: FortifyConfig) -> Self {
        Self { config }
    }

    /// Start an enrollment for `account` (usually the user's email).
    /// Persist `enrollment.stored`, show the URI and recovery codes
    /// once, and require [`confirm`](Self::confirm) before the
    /// account counts as protected.
    ///
    /// # Errors
    ///
    /// [`FortifyError::TwoFactorDisabled`] when two-factor is off,
    /// or a framework error when the secret cannot be encrypted
    /// (no application key).
    pub fn begin(&self, account: &str) -> laravel::Result<Enrollment> {
        if !self.config.two_factor_enabled {
            return Err(FortifyError::TwoFactorDisabled.into_laravel());
        }
        let secret = TotpSecret::generate();
        let recovery_codes = RecoveryCodes::generate(self.config.recovery_code_count);
        let stored = StoredTwoFactor {
            encrypted_secret: laravel::crypt::encrypt_string(secret.expose())?,
            recovery_hashes: RecoveryCodes::hash_all(&recovery_codes),
            confirmed: false,
            last_counter: None,
        };
        Ok(Enrollment {
            otpauth_uri: secret.otpauth_uri(self.config.issuer_name(), account),
            recovery_codes,
            stored,
        })
    }

    /// Confirm an enrollment with a code from the user's
    /// authenticator. On success the stored form is marked confirmed
    /// and the confirming counter is recorded, so the same code
    /// cannot immediately be replayed as a login. Persist the
    /// returned form.
    ///
    /// # Errors
    ///
    /// [`FortifyError::InvalidTwoFactorCode`] when the code does not
    /// match, or a framework error when the secret cannot be
    /// decrypted.
    pub async fn confirm<U: laravel::auth::Authenticatable>(
        &self,
        user: &U,
        stored: &StoredTwoFactor,
        code: &str,
    ) -> laravel::Result<StoredTwoFactor> {
        if !self.config.two_factor_enabled {
            return Err(FortifyError::TwoFactorDisabled.into_laravel());
        }
        // The same per-account budget as the login challenge: a
        // hijacked session must not brute-force the enrollment
        // code either.
        let digest = Sha256::digest(user_id_value(user).to_string().as_bytes());
        let budget_key = format!(
            "fortify:two-factor-confirm:{}",
            digest
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect::<String>()
        );
        let budget = laravel::rate_limit::Limit::per(
            self.config.two_factor_max_attempts.clamp(1, 20),
            std::time::Duration::from_secs(
                self.config.two_factor_challenge_seconds.clamp(30, 3600),
            ),
        );
        if let Err(too_many) = laravel::rate_limit::attempt(&budget_key, budget).await? {
            return Err(FortifyError::TooManyAttempts {
                retry_after_seconds: too_many.retry_after().as_secs().max(1),
            }
            .into_laravel());
        }
        let counter = self.verify_totp_inner(stored, code, now(), false)?;
        let _ = laravel::rate_limit::clear(&budget_key).await;
        let mut confirmed = stored.clone();
        confirmed.confirmed = true;
        confirmed.last_counter = Some(counter);
        let _ = laravel::event::dispatch(TwoFactorEnabled {
            user_id: user_id_value(user),
        })
        .await;
        Ok(confirmed)
    }

    /// Check a TOTP code against a stored enrollment at the current
    /// time, returning the counter to persist as the new
    /// `last_counter`. An unconfirmed enrollment never verifies.
    ///
    /// # Errors
    ///
    /// [`FortifyError::InvalidTwoFactorCode`] on any mismatch,
    /// replay, or unconfirmed enrollment; the refusal does not say
    /// which.
    pub fn verify_totp(
        &self,
        stored: &StoredTwoFactor,
        code: &str,
        unix_seconds: u64,
    ) -> laravel::Result<u64> {
        self.verify_totp_inner(stored, code, unix_seconds, true)
    }

    fn verify_totp_inner(
        &self,
        stored: &StoredTwoFactor,
        code: &str,
        unix_seconds: u64,
        require_confirmed: bool,
    ) -> laravel::Result<u64> {
        if require_confirmed && !stored.confirmed {
            return Err(FortifyError::InvalidTwoFactorCode.into_laravel());
        }
        let secret = TotpSecret::parse(&laravel::crypt::decrypt_string(&stored.encrypted_secret)?)
            .map_err(|_| FortifyError::InvalidTwoFactorCode.into_laravel())?;
        secret
            .verify(
                code,
                unix_seconds,
                self.config.two_factor_window,
                stored.last_counter,
            )
            .ok_or_else(|| FortifyError::InvalidTwoFactorCode.into_laravel())
    }

    /// Spend a recovery code, returning the stored form with that
    /// code removed, to persist. An unconfirmed enrollment has no
    /// spendable codes.
    ///
    /// # Errors
    ///
    /// [`FortifyError::InvalidTwoFactorCode`] when the code matches
    /// nothing stored.
    pub async fn spend_recovery_code<U: laravel::auth::Authenticatable>(
        &self,
        user: &U,
        stored: &StoredTwoFactor,
        code: &str,
    ) -> laravel::Result<StoredTwoFactor> {
        if !stored.confirmed {
            return Err(FortifyError::InvalidTwoFactorCode.into_laravel());
        }
        let remaining = RecoveryCodes::spend(&stored.recovery_hashes, code)
            .ok_or_else(|| FortifyError::InvalidTwoFactorCode.into_laravel())?;
        let mut updated = stored.clone();
        updated.recovery_hashes = remaining;
        let _ = laravel::event::dispatch(RecoveryCodeUsed {
            user_id: user_id_value(user),
            remaining: updated.recovery_hashes.len(),
        })
        .await;
        Ok(updated)
    }

    /// Issue a fresh set of recovery codes, invalidating every old
    /// one. Returns the plaintext codes to show once and the stored
    /// form to persist. Call this only behind a password
    /// confirmation.
    ///
    /// # Errors
    ///
    /// [`FortifyError::TwoFactorDisabled`] when two-factor is off or
    /// the enrollment is unconfirmed.
    pub fn regenerate_recovery_codes(
        &self,
        stored: &StoredTwoFactor,
    ) -> Result<(Vec<String>, StoredTwoFactor), FortifyError> {
        if !self.config.two_factor_enabled || !stored.confirmed {
            return Err(FortifyError::TwoFactorDisabled);
        }
        let codes = RecoveryCodes::generate(self.config.recovery_code_count);
        let mut updated = stored.clone();
        updated.recovery_hashes = RecoveryCodes::hash_all(&codes);
        Ok((codes, updated))
    }

    /// Record that two-factor was disabled, for the audit trail. The
    /// application deletes the stored enrollment; call this only
    /// behind a password confirmation.
    pub async fn disabled<U: laravel::auth::Authenticatable>(&self, user: &U) {
        let _ = laravel::event::dispatch(TwoFactorDisabled {
            user_id: user_id_value(user),
        })
        .await;
    }
}

impl StoredTwoFactor {
    /// Serialize for storage as one JSON value.
    ///
    /// # Errors
    ///
    /// A framework error when serialization fails.
    pub fn to_json(&self) -> laravel::Result<String> {
        Ok(serde_json::to_string(self)?)
    }

    /// Read back a value written by [`to_json`](Self::to_json).
    /// Malformed stored data is an error, never a silent
    /// "not enrolled", so corruption cannot drop the second factor.
    ///
    /// # Errors
    ///
    /// A framework error when the value is not a stored enrollment.
    pub fn from_json(value: &str) -> laravel::Result<Self> {
        // A real enrollment is a few hundred bytes. Cap the
        // document and its fields so a corrupt or hostile stored
        // value cannot make every login parse megabytes.
        if value.len() > 16 * 1024 {
            return Err(laravel::Error::msg(
                "stored two-factor value is too large".to_owned(),
            ));
        }
        let stored: Self = serde_json::from_str(value)?;
        if stored.encrypted_secret.len() > 4096
            || stored.recovery_hashes.len() > 64
            || stored.recovery_hashes.iter().any(|hash| hash.len() > 128)
        {
            return Err(laravel::Error::msg(
                "stored two-factor value is malformed".to_owned(),
            ));
        }
        Ok(stored)
    }
}

/// The current Unix time in seconds.
#[must_use]
pub fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

/// A user's ID in its JSON form, for events and session state.
#[must_use]
pub fn user_id_value<U: laravel::auth::Authenticatable>(user: &U) -> serde_json::Value {
    serde_json::to_value(user.auth_id()).unwrap_or(serde_json::Value::Null)
}

fn hotp(key: &[u8], counter: u64, digits: u32) -> String {
    let mut mac = HmacSha1::new_from_slice(key).expect("HMAC accepts any key length");
    mac.update(&counter.to_be_bytes());
    let digest = mac.finalize().into_bytes();
    let offset = (digest[digest.len() - 1] & 0x0f) as usize;
    let binary = (u32::from(digest[offset] & 0x7f) << 24)
        | (u32::from(digest[offset + 1]) << 16)
        | (u32::from(digest[offset + 2]) << 8)
        | u32::from(digest[offset + 3]);
    let modulus = 10u32.pow(digits);
    format!("{:0width$}", binary % modulus, width = digits as usize)
}

fn base32_encode(bytes: &[u8]) -> String {
    let mut out = String::new();
    for chunk in bytes.chunks(5) {
        let mut buffer = [0u8; 5];
        buffer[..chunk.len()].copy_from_slice(chunk);
        let value = u64::from_be_bytes([
            0, 0, 0, buffer[0], buffer[1], buffer[2], buffer[3], buffer[4],
        ]);
        let chars = match chunk.len() {
            1 => 2,
            2 => 4,
            3 => 5,
            4 => 7,
            _ => 8,
        };
        for i in 0..chars {
            let shift = 35 - 5 * i;
            out.push(BASE32[((value >> shift) & 0x1f) as usize] as char);
        }
    }
    out
}

fn base32_decode(text: &str) -> Option<Vec<u8>> {
    let text = text.trim_end_matches('=');
    let mut out = Vec::new();
    for chunk in text.as_bytes().chunks(8) {
        let mut value: u64 = 0;
        for &byte in chunk {
            let digit = BASE32.iter().position(|&c| c == byte)? as u64;
            value = (value << 5) | digit;
        }
        let bits = chunk.len() * 5;
        let bytes = bits / 8;
        value <<= 40 - bits;
        for i in 0..bytes {
            out.push((value >> (32 - 8 * i)) as u8);
        }
    }
    Some(out)
}

fn percent_encode(value: &str) -> String {
    let mut out = String::new();
    for byte in value.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(byte as char);
            }
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rfc6238_test_vectors() {
        // RFC 6238 Appendix B, SHA-1 seed "12345678901234567890".
        let secret = TotpSecret::parse(&base32_encode(b"12345678901234567890")).unwrap();
        assert_eq!(secret.code_at(59), "287082");
        assert_eq!(secret.code_at(1_111_111_109), "081804");
        assert_eq!(secret.code_at(1_111_111_111), "050471");
        assert_eq!(secret.code_at(1_234_567_890), "005924");
        assert_eq!(secret.code_at(2_000_000_000), "279037");
    }

    #[test]
    fn verify_rejects_replay_and_malformed_codes() {
        let secret = TotpSecret::generate();
        let code = secret.code_at(1_700_000_000);
        let counter = secret.verify(&code, 1_700_000_000, 1, None).unwrap();
        assert!(secret
            .verify(&code, 1_700_000_000, 1, Some(counter))
            .is_none());
        assert!(secret.verify("12345", 1_700_000_000, 1, None).is_none());
        assert!(secret.verify("abcdef", 1_700_000_000, 1, None).is_none());
        assert!(secret.verify("", 1_700_000_000, 1, None).is_none());
    }

    #[test]
    fn recovery_codes_are_single_use() {
        let codes = RecoveryCodes::generate(8);
        let hashes = RecoveryCodes::hash_all(&codes);
        let remaining = RecoveryCodes::spend(&hashes, &codes[0].to_uppercase()).unwrap();
        assert_eq!(remaining.len(), 7);
        assert!(RecoveryCodes::spend(&remaining, &codes[0]).is_none());
        assert!(RecoveryCodes::spend(&hashes, "zzzzz-zzzzz").is_none());
    }

    #[test]
    fn base32_round_trips() {
        for len in 1..=32 {
            let bytes: Vec<u8> = (0..len).map(|i| (i * 37 % 256) as u8).collect();
            assert_eq!(base32_decode(&base32_encode(&bytes)).unwrap(), bytes);
        }
    }
}
