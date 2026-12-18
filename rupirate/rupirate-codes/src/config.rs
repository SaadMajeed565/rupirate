use laravel::config::Section;

use crate::error::{CodesError, Result};
use crate::render::MAX_SIZE;

/// Configuration for the codes package, read from the environment.
///
/// Generating codes in code needs no configuration. These settings
/// govern only the optional signed image route: an endpoint that
/// serves a code image for a URL your application signed, so pages
/// and emails can reference a code by URL without embedding it.
///
/// There is deliberately no `Debug` implementation: the section
/// holds the signing key.
#[derive(Clone, Section)]
pub struct CodesConfig {
    /// Whether the signed image route is registered. Off by
    /// default: an image endpoint is attack surface an application
    /// should opt into.
    #[env("CODES_ROUTE_ENABLED", default = false)]
    pub route_enabled: bool,

    /// The path the signed image route answers on.
    #[env("CODES_ROUTE_PATH", default = "/codes/image")]
    pub route_path: String,

    /// The HMAC key that signs image URLs. Required when the route
    /// is enabled; the application refuses to boot without it,
    /// because an unsigned image endpoint is an open code
    /// generator anyone can point at arbitrary content.
    #[env("CODES_SIGNING_KEY", default = "")]
    pub signing_key: String,

    /// The largest image size, in pixels, the route will serve,
    /// whatever the signed URL asks for. Capped at
    /// [`MAX_SIZE`](crate::render::MAX_SIZE).
    #[env("CODES_MAX_SIZE", default = 1024)]
    pub max_size: u32,
}

impl CodesConfig {
    /// Validates the section for boot. Only the route settings are
    /// checked, and only when the route is enabled.
    ///
    /// # Errors
    ///
    /// Fails when the route is enabled without a signing key of at
    /// least 16 bytes, when the path is not a plain absolute
    /// path, or when the maximum size is out of range. Errors name
    /// the variable, never its value.
    pub fn validate(&self) -> Result<()> {
        if !self.route_enabled {
            return Ok(());
        }
        if self.signing_key.len() < 16 {
            return Err(CodesError::config(
                "CODES_SIGNING_KEY must be set to at least 16 bytes when CODES_ROUTE_ENABLED is true",
            ));
        }
        let path = &self.route_path;
        if !path.starts_with('/')
            || path.len() < 2
            || path.ends_with('/')
            || path.contains("//")
            || path.contains("..")
            || path.chars().any(|c| {
                c.is_whitespace()
                    || c.is_control()
                    || matches!(c, '?' | '#' | '{' | '}' | '*' | '\\' | '%' | ':')
            })
        {
            return Err(CodesError::config(
                "CODES_ROUTE_PATH must be a plain absolute path such as /codes/image",
            ));
        }
        if !(16..=MAX_SIZE).contains(&self.max_size) {
            return Err(CodesError::config(format!(
                "CODES_MAX_SIZE must be between 16 and {MAX_SIZE}"
            )));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn disabled_route_needs_nothing() {
        assert!(CodesConfig::default().validate().is_ok());
    }

    #[test]
    fn enabled_route_fails_closed() {
        let mut config = CodesConfig {
            route_enabled: true,
            ..Default::default()
        };
        let error = config.validate().unwrap_err();
        assert!(error.to_string().contains("CODES_SIGNING_KEY"));
        config.signing_key = "short".to_owned();
        assert!(config.validate().is_err());
        config.signing_key = "a-long-enough-signing-key".to_owned();
        assert!(config.validate().is_ok());
        config.route_path = "/codes/{data}".to_owned();
        assert!(config.validate().is_err());
        config.route_path = "codes/image".to_owned();
        assert!(config.validate().is_err());
        config.route_path = "/codes/image".to_owned();
        config.max_size = MAX_SIZE + 1;
        assert!(config.validate().is_err());
    }
}
