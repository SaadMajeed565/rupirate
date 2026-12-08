//! The honeypot: a hidden field bots fill in, plus a signed timestamp
//! that rejects submissions faster than a human could type.

use std::collections::HashMap;
use std::fmt;
use std::time::{SystemTime, UNIX_EPOCH};

use hmac::{Hmac, Mac};
use laravel::validation::{InputObject, InputValue};
use serde::Serialize;
use sha2::Sha256;
use subtle::ConstantTimeEq;

use crate::config::HoneypotConfig;

type HmacSha256 = Hmac<Sha256>;

/// Why a submission looks like spam.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HoneypotError {
    /// The honeypot field was filled in.
    Filled,
    /// The honeypot field was not submitted at all, while the time
    /// token was (or the fields are required).
    MissingField,
    /// The signed time field is missing.
    MissingToken,
    /// The time token doesn't verify, or is from the future.
    InvalidToken,
    /// Submitted faster than a human could.
    TooFast {
        waited_seconds: u64,
        min_seconds: u64,
    },
    /// The form is older than the allowed maximum age.
    Expired { age_seconds: u64, max_seconds: u64 },
    /// The configuration itself is invalid (bad field name or scope).
    InvalidConfiguration(String),
}

impl fmt::Display for HoneypotError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Filled => write!(f, "The honeypot field was filled in."),
            Self::MissingField => write!(f, "The honeypot field is missing."),
            Self::MissingToken => write!(f, "The honeypot time field is missing."),
            Self::InvalidToken => write!(f, "The honeypot time token is invalid."),
            Self::TooFast {
                waited_seconds,
                min_seconds,
            } => write!(
                f,
                "Form submitted after {waited_seconds}s, faster than the minimum {min_seconds}s."
            ),
            Self::Expired {
                age_seconds,
                max_seconds,
            } => write!(
                f,
                "Form is {age_seconds}s old, older than the maximum {max_seconds}s."
            ),
            Self::InvalidConfiguration(message) => write!(f, "{message}"),
        }
    }
}

impl std::error::Error for HoneypotError {}

/// What a submitted field looks like to the checker.
enum Seen<'a> {
    /// The field was not submitted at all.
    Missing,
    /// Submitted null, or exactly an empty string: empty to a human.
    /// Anything else, including only whitespace, counts as filled.
    Empty,
    /// Submitted text.
    Text(&'a str),
    /// Submitted as anything else: a number, boolean, array, object,
    /// or uploaded file. Never an empty honeypot field, never a token.
    Other,
}

/// The fields a form needs, as data instead of HTML: pass this to a
/// template (MiniJinja, Inertia, or JSON) when `render()` is not enough.
///
/// Every call to [`Honeypot::fields`] generates a fresh token, and a
/// fresh randomized honeypot field name when randomization is on.
#[derive(Debug, Clone, Serialize)]
pub struct Fields {
    /// Whether the honeypot is enabled. When false, the form needs no
    /// honeypot fields and `token` is empty.
    pub enabled: bool,
    /// The honeypot field name for this render.
    pub name_field: String,
    /// The signed timestamp field name.
    pub timing_field: String,
    /// The signed render time, bound to `name_field` and the scope.
    pub token: String,
}

impl Fields {
    /// The same HTML [`Honeypot::render`] produces, for these fields.
    /// Empty when the honeypot is disabled.
    pub fn html(&self) -> String {
        if !self.enabled {
            return String::new();
        }
        render_html(&self.name_field, &self.timing_field, &self.token)
    }
}

/// Spam protection for forms, in the shape of Spatie Honeypot: render a
/// hidden field plus a signed timestamp into the form, then validate the
/// submission — the field must stay empty and enough time must have
/// passed since the form was rendered.
#[derive(Clone)]
pub struct Honeypot {
    enabled: bool,
    required: bool,
    field: String,
    time_field: String,
    randomize: bool,
    check_timing: bool,
    min_seconds: u64,
    max_seconds: u64,
    scope: String,
    secret: Vec<u8>,
}

impl Honeypot {
    /// Build from config. Panics on an invalid configuration (a field
    /// name that is not an identifier, two equal field names, or a bad
    /// scope) so a misconfigured app fails at startup instead of
    /// silently accepting spam. Use [`Honeypot::try_new`] to check
    /// first and handle the error yourself.
    pub fn new(config: &HoneypotConfig) -> Self {
        match Self::try_new(config) {
            Ok(honeypot) => honeypot,
            Err(error) => panic!("invalid honeypot configuration: {error}"),
        }
    }

    /// Build from config, returning the configuration error instead of
    /// panicking.
    pub fn try_new(config: &HoneypotConfig) -> Result<Self, HoneypotError> {
        if !valid_field_name(&config.field) {
            return Err(HoneypotError::InvalidConfiguration(format!(
                "honeypot field name {:?} must start with an ASCII letter, contain only ASCII letters, digits, or underscores, and be at most 64 bytes",
                config.field
            )));
        }
        if !valid_field_name(&config.time_field) {
            return Err(HoneypotError::InvalidConfiguration(format!(
                "honeypot time field name {:?} must start with an ASCII letter, contain only ASCII letters, digits, or underscores, and be at most 64 bytes",
                config.time_field
            )));
        }
        if config.field == config.time_field {
            return Err(HoneypotError::InvalidConfiguration(format!(
                "honeypot field name {:?} must differ from the time field name",
                config.field
            )));
        }
        if config.scope.is_empty() || config.scope.len() > 64 || config.scope.contains('\0') {
            return Err(HoneypotError::InvalidConfiguration(
                "honeypot scope must be non-empty, at most 64 bytes, and contain no NUL bytes"
                    .to_string(),
            ));
        }
        let secret = if config.secret.is_empty() {
            // Random per-process secret from the OS: never time and
            // process id, which an attacker can guess. Set
            // HONEYPOT_SECRET in production so tokens survive a
            // restart and work across servers.
            let mut bytes = [0u8; 32];
            getrandom::fill(&mut bytes).expect(
                "the operating system must provide random bytes for the honeypot secret; \
                 set HONEYPOT_SECRET to use a fixed secret",
            );
            bytes.to_vec()
        } else {
            config.secret.clone().into_bytes()
        };
        Ok(Self {
            enabled: config.enabled,
            required: config.required,
            field: config.field.clone(),
            time_field: config.time_field.clone(),
            randomize: config.randomize,
            check_timing: config.check_timing,
            min_seconds: config.min_seconds,
            max_seconds: config.max_seconds,
            scope: config.scope.clone(),
            secret,
        })
    }

    /// Test helper: a honeypot with an explicit secret.
    pub fn with_secret(config: &HoneypotConfig, secret: impl Into<Vec<u8>>) -> Self {
        let mut honeypot = Self::new(config);
        honeypot.secret = secret.into();
        honeypot
    }

    /// A copy of this honeypot bound to another scope, so its tokens
    /// only validate on that form. The secret and all other settings
    /// are shared.
    pub fn with_scope(&self, scope: impl Into<String>) -> Self {
        let mut honeypot = self.clone();
        honeypot.scope = scope.into();
        honeypot
    }

    pub fn enabled(&self) -> bool {
        self.enabled
    }

    pub fn required(&self) -> bool {
        self.required
    }

    pub fn field(&self) -> &str {
        &self.field
    }

    pub fn time_field(&self) -> &str {
        &self.time_field
    }

    pub fn randomize(&self) -> bool {
        self.randomize
    }

    pub fn check_timing(&self) -> bool {
        self.check_timing
    }

    pub fn min_seconds(&self) -> u64 {
        self.min_seconds
    }

    pub fn max_seconds(&self) -> u64 {
        self.max_seconds
    }

    pub fn scope(&self) -> &str {
        &self.scope
    }

    /// The fields a form needs, as data. See [`Fields`].
    pub fn fields(&self) -> Fields {
        if !self.enabled {
            return Fields {
                enabled: false,
                name_field: self.field.clone(),
                timing_field: self.time_field.clone(),
                token: String::new(),
            };
        }
        let name_field = self.render_field_name();
        let token = self.time_token_for(now_seconds(), &name_field);
        Fields {
            enabled: true,
            name_field,
            timing_field: self.time_field.clone(),
            token,
        }
    }

    /// HTML to include in a form: the hidden honeypot field and the
    /// signed time field. The wrapper uses the `hidden` attribute, not
    /// an inline style, so a strict Content-Security-Policy that bans
    /// inline styles still hides the field. Empty when disabled.
    pub fn render(&self) -> String {
        self.fields().html()
    }

    /// The honeypot field name for this render: the configured name
    /// plus a random suffix when randomization is on, the configured
    /// name exactly when it is off.
    fn render_field_name(&self) -> String {
        if !self.randomize {
            return self.field.clone();
        }
        let mut suffix = [0u8; 3];
        match getrandom::fill(&mut suffix) {
            Ok(()) => format!("{}_{}", self.field, hex::encode(suffix)),
            // Randomness is unavailable: fall back to the plain name
            // rather than failing the render. The form still works;
            // only the per-render randomization is lost.
            Err(_) => self.field.clone(),
        }
    }

    /// Signed time token for a Unix timestamp, bound to the configured
    /// honeypot field name and this scope:
    /// `{timestamp}.{field}.{hmac}`.
    pub fn time_token(&self, timestamp: u64) -> String {
        self.time_token_for(timestamp, &self.field)
    }

    /// Signed time token for a Unix timestamp and a honeypot field
    /// name, bound to this scope: `{timestamp}.{field}.{hmac}`.
    pub fn time_token_for(&self, timestamp: u64, field: &str) -> String {
        format!(
            "{timestamp}.{field}.{}",
            hex::encode(self.signature(timestamp, field))
        )
    }

    /// The HMAC over the scope, timestamp, and field name. The fields
    /// are NUL-separated with a version prefix, so no two different
    /// triples sign the same bytes; the timestamp is digits only and
    /// the field name is a validated identifier, so neither can smuggle
    /// in a separator.
    fn signature(&self, timestamp: u64, field: &str) -> Vec<u8> {
        let mut mac = HmacSha256::new_from_slice(&self.secret).expect("HMAC accepts any key");
        mac.update(b"rupirate-honeypot-v1\0");
        mac.update(self.scope.as_bytes());
        mac.update(b"\0");
        mac.update(timestamp.to_string().as_bytes());
        mac.update(b"\0");
        mac.update(field.as_bytes());
        mac.finalize().into_bytes().to_vec()
    }

    /// Verify a token: the render time and the honeypot field name it
    /// was bound to. The timestamp must be canonical (no leading
    /// zeros), the signature must verify in constant time, and the
    /// token must have exactly three parts.
    fn verify_token(&self, token: &str) -> Option<(u64, String)> {
        let (timestamp_text, rest) = token.split_once('.')?;
        let timestamp: u64 = timestamp_text.parse().ok()?;
        if timestamp_text != timestamp.to_string() {
            return None;
        }
        let (field, signature) = rest.rsplit_once('.')?;
        if field.is_empty() {
            return None;
        }
        let expected = self.signature(timestamp, field);
        let given = hex::decode(signature).ok()?;
        if constant_time_eq(&expected, &given) {
            Some((timestamp, field.to_string()))
        } else {
            None
        }
    }

    /// Validate submitted fields against the current time.
    pub fn validate(&self, fields: &HashMap<String, String>) -> Result<(), HoneypotError> {
        self.validate_at(fields, now_seconds())
    }

    /// Validate submitted fields against an explicit time (for tests).
    pub fn validate_at(
        &self,
        fields: &HashMap<String, String>,
        now: u64,
    ) -> Result<(), HoneypotError> {
        self.check_with(
            |name| match fields.get(name) {
                None => Seen::Missing,
                Some(value) if value.is_empty() => Seen::Empty,
                Some(value) => Seen::Text(value),
            },
            now,
        )
    }

    /// Validate submitted fields given as JSON values (as the
    /// middleware reads them) against the current time. A trap field
    /// submitted as a number, boolean, array, object, or file counts
    /// as filled; a token submitted as anything but a string counts
    /// as invalid.
    pub fn validate_values(
        &self,
        fields: &HashMap<String, serde_json::Value>,
    ) -> Result<(), HoneypotError> {
        self.validate_values_at(fields, now_seconds())
    }

    /// Validate JSON-valued fields against an explicit time (for tests).
    pub fn validate_values_at(
        &self,
        fields: &HashMap<String, serde_json::Value>,
        now: u64,
    ) -> Result<(), HoneypotError> {
        self.check_with(
            |name| match fields.get(name) {
                None => Seen::Missing,
                Some(serde_json::Value::Null) => Seen::Empty,
                Some(serde_json::Value::String(value)) if value.is_empty() => Seen::Empty,
                Some(serde_json::Value::String(value)) => Seen::Text(value),
                Some(_) => Seen::Other,
            },
            now,
        )
    }

    /// Validate the request's full input tree against the current
    /// time, as the validation rule does. Same value rules as
    /// [`Honeypot::validate_values`].
    pub fn validate_input(&self, input: &InputObject) -> Result<(), HoneypotError> {
        self.validate_input_at(input, now_seconds())
    }

    /// Validate the request's full input tree against an explicit
    /// time (for tests).
    pub fn validate_input_at(&self, input: &InputObject, now: u64) -> Result<(), HoneypotError> {
        self.check_with(
            |name| match input.get(name) {
                None => Seen::Missing,
                Some(InputValue::Null) => Seen::Empty,
                Some(InputValue::String(value)) if value.is_empty() => Seen::Empty,
                Some(InputValue::String(value)) => Seen::Text(value),
                Some(_) => Seen::Other,
            },
            now,
        )
    }

    /// The one checker every `validate` method runs: the trap field
    /// must stay empty, the time token must verify, and enough time
    /// must have passed. The trap name comes from the token when the
    /// token is present (that is how a randomized name is found back);
    /// with the timing check off, or a missing token, the configured
    /// name is used.
    fn check_with<'s, F>(&self, lookup: F, now: u64) -> Result<(), HoneypotError>
    where
        F: Fn(&str) -> Seen<'s>,
    {
        if !self.enabled {
            return Ok(());
        }
        // 1. Timing token: verify the signature only. The age is
        // checked after the trap, so a filled trap reports `Filled`
        // even on a too-fast submission.
        let mut trap_name = self.field.clone();
        let mut rendered_at: Option<u64> = None;
        let mut token_missing = false;
        if self.check_timing {
            match lookup(&self.time_field) {
                Seen::Missing | Seen::Empty => token_missing = true,
                Seen::Text(token) => match self.verify_token(token) {
                    Some((timestamp, field)) => {
                        rendered_at = Some(timestamp);
                        trap_name = field;
                    }
                    None => return Err(HoneypotError::InvalidToken),
                },
                Seen::Other => return Err(HoneypotError::InvalidToken),
            }
        }
        // 2. A missing token is spam when the fields are required, or
        // when the trap was supplied without it (a partial pair). Both
        // fields absent passes when the fields are not required.
        if token_missing {
            if self.required {
                return Err(HoneypotError::MissingToken);
            }
            if !matches!(lookup(&self.field), Seen::Missing) {
                return Err(HoneypotError::MissingToken);
            }
            return Ok(());
        }
        // 3. Trap field: absent is spam when the fields are required,
        // or when a token was supplied without it (a partial pair).
        // Null and exactly empty text are empty; anything else,
        // including only whitespace, is filled.
        match lookup(&trap_name) {
            Seen::Missing => {
                if self.required || rendered_at.is_some() {
                    return Err(HoneypotError::MissingField);
                }
                return Ok(());
            }
            Seen::Empty => {}
            Seen::Text(_) | Seen::Other => return Err(HoneypotError::Filled),
        }
        // 4. Age: a future render time is a forged token.
        if let Some(rendered_at) = rendered_at {
            if rendered_at > now {
                return Err(HoneypotError::InvalidToken);
            }
            let age = now - rendered_at;
            if age < self.min_seconds {
                return Err(HoneypotError::TooFast {
                    waited_seconds: age,
                    min_seconds: self.min_seconds,
                });
            }
            if age > self.max_seconds {
                return Err(HoneypotError::Expired {
                    age_seconds: age,
                    max_seconds: self.max_seconds,
                });
            }
        }
        Ok(())
    }
}

/// A field name is valid when it starts with an ASCII letter, contains
/// only ASCII letters, digits, or underscores, and is at most 64 bytes.
/// This keeps names safe to interpolate into the rendered HTML and
/// unambiguous inside the signed token.
fn valid_field_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 64
        && name
            .bytes()
            .next()
            .is_some_and(|byte| byte.is_ascii_alphabetic())
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
}

/// HTML for one render of the honeypot fields.
fn render_html(field: &str, time_field: &str, token: &str) -> String {
    format!(
        "<div hidden aria-hidden=\"true\">\
         <label for=\"{field}\">Leave this field empty</label>\
         <input type=\"text\" id=\"{field}\" name=\"{field}\" value=\"\" autocomplete=\"off\" tabindex=\"-1\">\
         </div>\
         <input type=\"hidden\" name=\"{time_field}\" value=\"{token}\">",
        field = field,
        time_field = time_field,
        token = token,
    )
}

fn now_seconds() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Compare two byte strings without leaking, through timing, where they
/// first differ: every byte is always examined, so a wrong first byte
/// takes as long as a wrong last byte. Delegates to the `subtle` crate,
/// which returns `false` on a length mismatch — lengths are not secret
/// here (the expected value is a fixed-length HMAC).
fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    a.ct_eq(b).unwrap_u8() == 1
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_config() -> HoneypotConfig {
        HoneypotConfig {
            enabled: true,
            required: true,
            field: "extra_email".to_string(),
            time_field: "honeypot_time".to_string(),
            randomize: true,
            check_timing: true,
            min_seconds: 1,
            max_seconds: 7200,
            scope: "honeypot".to_string(),
            secret: "test-secret".to_string(),
        }
    }

    fn honeypot() -> Honeypot {
        Honeypot::new(&test_config())
    }

    fn fields(honeypot: &Honeypot, rendered_at: u64, filled: &str) -> HashMap<String, String> {
        HashMap::from([
            ("extra_email".to_string(), filled.to_string()),
            (
                "honeypot_time".to_string(),
                honeypot.time_token(rendered_at),
            ),
        ])
    }

    #[test]
    fn human_submission_passes() {
        let honeypot = honeypot();
        assert!(honeypot
            .validate_at(&fields(&honeypot, 1_000_000, ""), 1_000_010)
            .is_ok());
    }

    #[test]
    fn filled_honeypot_field_is_spam() {
        let honeypot = honeypot();
        assert_eq!(
            honeypot.validate_at(&fields(&honeypot, 1_000_000, "bot@example.com"), 1_000_010),
            Err(HoneypotError::Filled)
        );
    }

    #[test]
    fn whitespace_only_honeypot_field_is_spam() {
        // Only null and exactly empty text are empty. A bot filling
        // the hidden field with spaces is still filling it.
        let honeypot = honeypot();
        assert_eq!(
            honeypot.validate_at(&fields(&honeypot, 1_000_000, "   "), 1_000_010),
            Err(HoneypotError::Filled)
        );
    }

    #[test]
    fn too_fast_submission_is_spam() {
        let honeypot = honeypot();
        assert_eq!(
            honeypot.validate_at(&fields(&honeypot, 1_000_000, ""), 1_000_000),
            Err(HoneypotError::TooFast {
                waited_seconds: 0,
                min_seconds: 1
            })
        );
    }

    #[test]
    fn missing_or_tampered_token_is_spam() {
        let honeypot = honeypot();
        assert_eq!(
            honeypot.validate_at(&HashMap::new(), 1_000_010),
            Err(HoneypotError::MissingToken)
        );
        let mut bad = fields(&honeypot, 1_000_000, "");
        bad.insert("honeypot_time".to_string(), "1000000.deadbeef".to_string());
        assert_eq!(
            honeypot.validate_at(&bad, 1_000_010),
            Err(HoneypotError::InvalidToken)
        );
        let mut future = fields(&honeypot, 2_000_000, "");
        future.insert("honeypot_time".to_string(), honeypot.time_token(2_000_000));
        assert_eq!(
            honeypot.validate_at(&future, 1_000_010),
            Err(HoneypotError::InvalidToken)
        );
    }

    #[test]
    fn expired_form_is_spam() {
        let honeypot = honeypot();
        assert_eq!(
            honeypot.validate_at(&fields(&honeypot, 1_000_000, ""), 1_000_000 + 7201),
            Err(HoneypotError::Expired {
                age_seconds: 7201,
                max_seconds: 7200
            })
        );
    }

    #[test]
    fn disabled_honeypot_accepts_everything_and_renders_nothing() {
        let mut config = test_config();
        config.enabled = false;
        let honeypot = Honeypot::new(&config);
        assert!(honeypot
            .validate_at(
                &HashMap::from([("extra_email".to_string(), "bot".to_string())]),
                0
            )
            .is_ok());
        assert_eq!(honeypot.render(), "");
        assert!(!honeypot.fields().enabled);
        assert_eq!(honeypot.fields().token, "");
        config.enabled = true;
        assert!(Honeypot::new(&config)
            .validate_at(&HashMap::new(), 0)
            .is_err());
    }

    #[test]
    fn render_contains_both_fields_without_inline_styles() {
        let html = honeypot().render();
        assert!(html.contains("name=\"honeypot_time\""));
        assert!(html.contains("hidden"));
        assert!(!html.contains("style="));
    }

    #[test]
    fn token_comparison_is_constant_time_and_full_length() {
        // The HMAC comparison must not short-circuit on the first
        // differing byte (timing oracle), and must compare the whole
        // signature — a difference in the LAST byte, or a length
        // mismatch, must reject just like a first-byte difference.
        assert!(constant_time_eq(b"abc", b"abc"));
        assert!(!constant_time_eq(b"abc", b"abd"));
        assert!(!constant_time_eq(b"abc", b"xbc"));
        assert!(!constant_time_eq(b"abc", b"ab"));
        assert!(!constant_time_eq(b"abc", b"abcd"));
        assert!(!constant_time_eq(b"", b"a"));
        assert!(constant_time_eq(b"", b""));
        // A token differing only in its final signature byte is rejected.
        let honeypot = honeypot();
        let good = honeypot.time_token(1_000_000);
        let mut tampered = good.clone();
        let last = tampered.pop().unwrap();
        tampered.push(if last == '0' { '1' } else { '0' });
        assert_ne!(good, tampered);
        let mut bad = fields(&honeypot, 1_000_000, "");
        bad.insert("honeypot_time".to_string(), tampered);
        assert_eq!(
            honeypot.validate_at(&bad, 1_000_010),
            Err(HoneypotError::InvalidToken)
        );
    }

    #[test]
    fn randomized_field_names_validate_through_their_token() {
        // Every render gets a different trap name, and a submission
        // using that render's name validates: the token carries the
        // name it was rendered with.
        let honeypot = honeypot();
        let first = honeypot.fields();
        let second = honeypot.fields();
        assert_ne!(first.name_field, second.name_field);
        assert!(first.name_field.starts_with("extra_email_"));
        assert_ne!(first.token, second.token);
        for rendered in [&first, &second] {
            let submitted = HashMap::from([
                (rendered.name_field.clone(), String::new()),
                ("honeypot_time".to_string(), rendered.token.clone()),
            ]);
            // The token was rendered at the real current time, so
            // validate just after it.
            assert!(honeypot.validate_at(&submitted, now_seconds() + 10).is_ok());
        }
        // A token rendered for one randomized name does not validate a
        // submission under a different name.
        let wrong = HashMap::from([
            ("extra_email".to_string(), String::new()),
            ("honeypot_time".to_string(), first.token.clone()),
        ]);
        assert_eq!(
            honeypot.validate_at(&wrong, 1_000_010),
            Err(HoneypotError::MissingField)
        );
    }

    #[test]
    fn randomization_can_be_turned_off() {
        let mut config = test_config();
        config.randomize = false;
        let honeypot = Honeypot::new(&config);
        assert_eq!(honeypot.fields().name_field, "extra_email");
        assert!(honeypot.render().contains("name=\"extra_email\""));
    }

    #[test]
    fn scope_binds_tokens_to_one_form() {
        let honeypot = honeypot();
        let register = honeypot.with_scope("register");
        let token = register.time_token(1_000_000);
        let submitted = HashMap::from([
            ("extra_email".to_string(), String::new()),
            ("honeypot_time".to_string(), token),
        ]);
        assert!(register.validate_at(&submitted, 1_000_010).is_ok());
        // The same token does not validate under another scope.
        assert_eq!(
            honeypot.validate_at(&submitted, 1_000_010),
            Err(HoneypotError::InvalidToken)
        );
        assert_eq!(
            honeypot
                .with_scope("contact")
                .validate_at(&submitted, 1_000_010),
            Err(HoneypotError::InvalidToken)
        );
    }

    #[test]
    fn timing_check_can_be_turned_off() {
        let mut config = test_config();
        config.check_timing = false;
        let honeypot = Honeypot::new(&config);
        // No token at all passes when the trap is empty.
        assert!(honeypot
            .validate_at(
                &HashMap::from([("extra_email".to_string(), String::new())]),
                1_000_000
            )
            .is_ok());
        // A garbage token is ignored, not rejected.
        assert!(honeypot
            .validate_at(
                &HashMap::from([
                    ("extra_email".to_string(), String::new()),
                    ("honeypot_time".to_string(), "garbage".to_string()),
                ]),
                1_000_000
            )
            .is_ok());
        // A filled trap is still spam.
        assert_eq!(
            honeypot.validate_at(
                &HashMap::from([("extra_email".to_string(), "bot".to_string())]),
                1_000_000
            ),
            Err(HoneypotError::Filled)
        );
    }

    #[test]
    fn unrequired_fields_pass_only_when_both_are_absent() {
        let mut config = test_config();
        config.required = false;
        let honeypot = Honeypot::new(&config);
        // Both absent passes.
        assert!(honeypot.validate_at(&HashMap::new(), 1_000_010).is_ok());
        // Trap present without a token is a partial pair: spam.
        assert_eq!(
            honeypot.validate_at(
                &HashMap::from([("extra_email".to_string(), String::new())]),
                1_000_010
            ),
            Err(HoneypotError::MissingToken)
        );
        // Token present without the trap is a partial pair: spam.
        let token_only =
            HashMap::from([("honeypot_time".to_string(), honeypot.time_token(1_000_000))]);
        assert_eq!(
            honeypot.validate_at(&token_only, 1_000_010),
            Err(HoneypotError::MissingField)
        );
        // Both present and valid passes.
        assert!(honeypot
            .validate_at(&fields(&honeypot, 1_000_000, ""), 1_000_010)
            .is_ok());
    }

    #[test]
    fn section_default_matches_env_defaults() {
        // `..Default::default()` is how callers build a config with
        // only some fields set. The `Section` derive must fill the
        // env defaults, not the plain type defaults (which would
        // silently disable the honeypot).
        let config = HoneypotConfig::default();
        assert!(config.enabled);
        assert!(config.required);
        assert_eq!(config.field, "extra_email");
        assert_eq!(config.time_field, "honeypot_time");
        assert!(config.randomize);
        assert!(config.check_timing);
        assert_eq!(config.min_seconds, 1);
        assert_eq!(config.max_seconds, 7200);
        assert_eq!(config.scope, "honeypot");
        assert_eq!(config.secret, "");
    }

    #[test]
    fn invalid_configuration_is_rejected() {
        let mut config = test_config();
        config.field = "bad-name".to_string();
        assert!(matches!(
            Honeypot::try_new(&config),
            Err(HoneypotError::InvalidConfiguration(_))
        ));
        config = test_config();
        config.field = "1abc".to_string();
        assert!(Honeypot::try_new(&config).is_err());
        config = test_config();
        config.time_field = "extra_email".to_string();
        assert!(Honeypot::try_new(&config).is_err());
        config = test_config();
        config.scope = String::new();
        assert!(Honeypot::try_new(&config).is_err());
        assert!(Honeypot::try_new(&test_config()).is_ok());
    }

    #[test]
    fn non_canonical_and_short_tokens_are_rejected() {
        let honeypot = honeypot();
        // Leading zeros: the timestamp parses, but the token was not
        // issued for the canonical spelling.
        let token = honeypot.time_token(1_000_000);
        let forged = token.replacen("1000000", "01000000", 1);
        let bad = HashMap::from([
            ("extra_email".to_string(), String::new()),
            ("honeypot_time".to_string(), forged),
        ]);
        assert_eq!(
            honeypot.validate_at(&bad, 1_000_010),
            Err(HoneypotError::InvalidToken)
        );
        // Two-part tokens (no field segment) are rejected.
        let short = HashMap::from([
            ("extra_email".to_string(), String::new()),
            ("honeypot_time".to_string(), "1000000.deadbeef".to_string()),
        ]);
        assert_eq!(
            honeypot.validate_at(&short, 1_000_010),
            Err(HoneypotError::InvalidToken)
        );
    }

    #[test]
    fn json_values_cannot_stand_in_for_fields() {
        use serde_json::{json, Value};
        let honeypot = honeypot();
        let token = honeypot.time_token(1_000_000);
        // A trap submitted as an array or number is filled.
        for trap in [json!(["bot"]), json!(1), json!(true)] {
            let submitted: HashMap<String, Value> = HashMap::from([
                ("extra_email".to_string(), trap),
                ("honeypot_time".to_string(), json!(token)),
            ]);
            assert_eq!(
                honeypot.validate_values_at(&submitted, 1_000_010),
                Err(HoneypotError::Filled)
            );
        }
        // A token submitted as a number is invalid, not missing.
        let submitted: HashMap<String, Value> = HashMap::from([
            ("extra_email".to_string(), json!("")),
            ("honeypot_time".to_string(), json!(1_000_000)),
        ]);
        assert_eq!(
            honeypot.validate_values_at(&submitted, 1_000_010),
            Err(HoneypotError::InvalidToken)
        );
        // Null trap and string token validate.
        let submitted: HashMap<String, Value> = HashMap::from([
            ("extra_email".to_string(), Value::Null),
            ("honeypot_time".to_string(), json!(token)),
        ]);
        assert!(honeypot.validate_values_at(&submitted, 1_000_010).is_ok());
        // Nested fields elsewhere in the body do not break validation.
        let submitted: HashMap<String, Value> = HashMap::from([
            ("extra_email".to_string(), json!("")),
            ("honeypot_time".to_string(), json!(token)),
            ("tags".to_string(), json!(["a", "b"])),
            ("address".to_string(), json!({"city": "Springfield"})),
        ]);
        assert!(honeypot.validate_values_at(&submitted, 1_000_010).is_ok());
    }

    #[test]
    fn per_process_secret_is_random_not_time_based() {
        // Two honeypots built without a configured secret must not
        // share a secret: tokens from one must not verify under the
        // other. (With the old time-plus-pid secret, two instances
        // built in the same nanosecond window could collide.)
        let config = HoneypotConfig {
            secret: String::new(),
            ..test_config()
        };
        let first = Honeypot::new(&config);
        let second = Honeypot::new(&config);
        let token = first.time_token(1_000_000);
        let submitted = HashMap::from([
            ("extra_email".to_string(), String::new()),
            ("honeypot_time".to_string(), token),
        ]);
        assert_eq!(
            second.validate_at(&submitted, 1_000_010),
            Err(HoneypotError::InvalidToken)
        );
    }
}
