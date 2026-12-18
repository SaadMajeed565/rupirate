//! The honeypot as a framework validation rule.
//!
//! Attach [`HoneypotRule`] to the timing field of a form input to check
//! the whole submission through the normal validation pipeline, instead
//! of (or as well as) the middleware:
//!
//! ```ignore
//! use laravel::validation::{Field, RuleError, Validate, ValidationRule};
//! use rupirate_captcha::honeypot::HoneypotRule;
//!
//! #[derive(serde::Deserialize, Validate)]
//! #[validate(anyone)]
//! struct Contact {
//!     #[validate(required)]
//!     message: String,
//!     #[validate(HoneypotRule)]
//!     honeypot_time: Option<serde_json::Value>,
//! }
//! ```
//!
//! The rule is implicit: it runs even when the timing field is absent
//! or blank. It reads the complete input tree, so a trap field
//! submitted as a number, boolean, array, object, or file counts as
//! filled, and null and exactly empty text count as empty. Rule
//! failures use the framework's normal validation response. Use the
//! middleware when the distinction matters between a field the
//! framework already normalized (a blank turned to null, a duplicate
//! already discarded) and the raw submission.

use laravel::validation::{Field, RuleError, ValidationRule};

/// A validation rule that checks the honeypot on a form submission.
/// See the module docs for how to attach it.
pub struct HoneypotRule;

impl ValidationRule for HoneypotRule {
    async fn validate(&self, field: &Field<'_>) -> Result<(), RuleError> {
        let honeypot = laravel::resolve::<crate::honeypot::Honeypot>().await?;
        match honeypot.validate_input(field.input) {
            Ok(()) => Ok(()),
            Err(_) => {
                Err(field.reject("This form could not be accepted. Reload the page and try again."))
            }
        }
    }

    fn implicit(&self) -> bool {
        true
    }
}
