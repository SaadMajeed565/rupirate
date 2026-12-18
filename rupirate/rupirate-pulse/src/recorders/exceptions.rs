//! Exception recording: 5xx responses and explicit reports.

use crate::aggregates::kind;
use crate::pulse::Pulse;
use crate::recorders::requests::route_key;
use crate::sanitize::{sanitize_text, truncate, MAX_KEY_CHARS};

/// Exceptions, counted by where they happened.
///
/// The middleware records every 5xx response by method,
/// normalized path, and status. The framework exposes no global
/// exception-report hook a package can subscribe to, so handled
/// exceptions are recorded explicitly with
/// [`Exceptions::record`]. Messages are not stored unless
/// `PULSE_STORE_EXCEPTION_MESSAGES` is on, and then only
/// sanitized and truncated: messages carry user data, names
/// aggregate.
#[derive(Clone)]
pub struct Exceptions {
    pulse: Pulse,
}

impl Exceptions {
    /// Build over a pulse instance.
    #[must_use]
    pub fn new(pulse: Pulse) -> Self {
        Self { pulse }
    }

    /// Record a 5xx response. Other statuses and excluded paths
    /// are skipped.
    pub fn record_response(&self, method: &str, path: &str, status: u16) {
        if status < 500 || self.pulse.config().is_excluded(path) {
            return;
        }
        let key = truncate(
            &format!("{} {}", route_key(method, path), status),
            MAX_KEY_CHARS,
        );
        self.pulse.push(kind::EXCEPTION, key, 0);
    }

    /// Record one handled exception by name, such as the error
    /// type. The message is kept only when configured, sanitized
    /// and truncated either way.
    pub fn record(&self, name: &str, message: Option<&str>) {
        let mut key = sanitize_text(name);
        if key.is_empty() {
            key = "unknown exception".to_owned();
        }
        if self.pulse.config().store_exception_messages {
            if let Some(message) = message {
                let message = sanitize_text(message);
                if !message.is_empty() {
                    key = truncate(&format!("{key}: {message}"), MAX_KEY_CHARS);
                }
            }
        }
        self.pulse.push(kind::EXCEPTION, key, 0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::PulseConfig;

    #[test]
    fn only_5xx_responses_record() {
        let pulse = Pulse::new(PulseConfig::default());
        pulse.exceptions().record_response("GET", "/checkout", 200);
        pulse.exceptions().record_response("GET", "/checkout", 404);
        pulse
            .exceptions()
            .record_response("GET", "/checkout/42", 500);
        pulse.exceptions().record_response("GET", "/pulse", 500);
        assert_eq!(pulse.buffered(), 1);
    }
}
