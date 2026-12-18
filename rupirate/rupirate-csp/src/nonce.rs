//! The per-request nonce that lets your own inline scripts and
//! styles through the policy.

/// A fresh nonce for one request.
///
/// The middleware generates one per request when the policy uses a
/// nonce, hands it to the framework with
/// `laravel::view::use_csp_nonce`, and renders it into the header.
/// Templates then read the same value with `{{ csp_nonce() }}`, and
/// Vite tags carry it automatically. That is the framework's own
/// nonce storage, reused rather than forked: there is exactly one
/// nonce per request, and the header and the page always agree.
///
/// A nonce is never reused across requests. Reuse would let an
/// attacker who saw one page replay its nonce on the next, which is
/// the attack nonces exist to stop.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Nonce(String);

/// How many characters a generated nonce has. 32 alphanumeric
/// characters from the operating system's random source carry about
/// 190 bits, far past the 128 bits CSP asks for.
pub const NONCE_LENGTH: usize = 32;

impl Nonce {
    /// Generate a fresh nonce from the operating system's random
    /// source, through the framework's `laravel::str::random` (the
    /// same call the framework's own CSP example makes).
    ///
    /// # Panics
    ///
    /// Panics when the operating system cannot provide random
    /// bytes, rather than sending a policy with a guessable nonce.
    #[must_use]
    pub fn generate() -> Self {
        Self(laravel::str::random(NONCE_LENGTH))
    }

    /// The nonce value, as templates read it from `csp_nonce()`.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Whether `value` is shaped like a nonce this package would
    /// put in a header. The middleware checks a nonce a handler set
    /// itself against this before trusting it in the header, so a
    /// value carrying header syntax can never reach the policy.
    #[must_use]
    pub fn is_valid(value: &str) -> bool {
        (16..=128).contains(&value.len())
            && value
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '/' | '=' | '-' | '_'))
    }
}

impl std::fmt::Display for Nonce {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}
