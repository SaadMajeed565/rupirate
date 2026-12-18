//! Request recording: usage for every sampled request, slow
//! routes past the threshold.

use crate::aggregates::kind;
use crate::pulse::Pulse;
use crate::sanitize::{normalize_path, truncate, MAX_KEY_CHARS};

/// The aggregation key for one request: method and normalized
/// path. The query string is never recorded.
#[must_use]
pub(crate) fn route_key(method: &str, path: &str) -> String {
    let method: String = method
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-')
        .take(16)
        .collect::<String>()
        .to_ascii_uppercase();
    let method = if method.is_empty() { "GET" } else { &method };
    truncate(&format!("{method} {}", normalize_path(path)), MAX_KEY_CHARS)
}

/// Request usage: counts and durations per route.
///
/// The middleware feeds this recorder; call it directly to record
/// requests from a custom server. Sampling applies here and only
/// here: slow routes and exceptions always record.
#[derive(Clone)]
pub struct Usage {
    pulse: Pulse,
}

impl Usage {
    /// Build over a pulse instance.
    #[must_use]
    pub fn new(pulse: Pulse) -> Self {
        Self { pulse }
    }

    /// Record one request. Excluded paths and out-of-sample
    /// requests are skipped.
    pub fn record(&self, method: &str, path: &str, duration_ms: i64) {
        if self.pulse.config().is_excluded(path) || !self.pulse.in_sample() {
            return;
        }
        self.pulse
            .push(kind::ROUTE, route_key(method, path), duration_ms);
    }
}

/// Slow routes: requests at or above the configured threshold,
/// recorded regardless of sampling.
#[derive(Clone)]
pub struct SlowRoutes {
    pulse: Pulse,
}

impl SlowRoutes {
    /// Build over a pulse instance.
    #[must_use]
    pub fn new(pulse: Pulse) -> Self {
        Self { pulse }
    }

    /// Record one request when it is slow enough to count.
    pub fn record(&self, method: &str, path: &str, duration_ms: i64) {
        if self.pulse.config().is_excluded(path) || duration_ms < self.pulse.config().slow_route_ms
        {
            return;
        }
        self.pulse
            .push(kind::SLOW_ROUTE, route_key(method, path), duration_ms);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::PulseConfig;

    #[test]
    fn route_keys_normalize_and_exclude() {
        assert_eq!(route_key("get", "/users/42"), "GET /users/{id}");
        let pulse = Pulse::new(PulseConfig::default());
        pulse.usage().record("GET", "/health", 5);
        pulse.usage().record("GET", "/dashboard", 5);
        pulse.slow_routes().record("GET", "/dashboard", 5);
        pulse.slow_routes().record("GET", "/reports", 5_000);
        assert_eq!(pulse.buffered(), 2);
    }
}
