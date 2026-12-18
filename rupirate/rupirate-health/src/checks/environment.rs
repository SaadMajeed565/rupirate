//! The environment check: required variables are set.

use std::future::Future;
use std::pin::Pin;

use crate::check::{Check, CheckContext};
use crate::report::CheckOutcome;

/// Verify required environment variables are set and non-empty.
///
/// Only the names of missing variables are reported, never
/// values. With no variables configured the check warns instead
/// of passing vacuously, so an empty configuration cannot look
/// like verification.
#[derive(Debug, Clone, Default)]
pub struct EnvironmentCheck {
    vars: Vec<String>,
}

impl EnvironmentCheck {
    /// Require each named variable to be set and non-empty.
    #[must_use]
    pub fn new(vars: Vec<String>) -> Self {
        Self { vars }
    }
}

impl Check for EnvironmentCheck {
    fn name(&self) -> &str {
        "environment"
    }

    fn run<'a>(
        &'a self,
        _context: &'a CheckContext,
    ) -> Pin<Box<dyn Future<Output = CheckOutcome> + Send + 'a>> {
        Box::pin(async move {
            if self.vars.is_empty() {
                return CheckOutcome::warning("no environment variables are configured");
            }
            let missing: Vec<&str> = self
                .vars
                .iter()
                .filter(|name| std::env::var(name).map_or(true, |value| value.is_empty()))
                .map(String::as_str)
                .collect();
            if missing.is_empty() {
                CheckOutcome::ok_with("required environment variables are set")
                    .meta("required", self.vars.len())
            } else {
                CheckOutcome::failed("required environment variables are missing")
                    .meta("missing", missing.join(","))
            }
        })
    }
}
