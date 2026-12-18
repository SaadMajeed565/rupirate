//! Errors a tool, resource, or prompt handler can return.
//!
//! The split that matters for safety: [`McpError::public`] messages
//! are shown to the calling agent, [`McpError::internal`] messages
//! never are. An internal error reaches the caller as a fixed
//! generic sentence; the detail goes to the application log. Build
//! public messages from your own words, never by interpolating
//! database errors, file paths, or upstream responses.

use std::fmt;

/// An error returned by a handler, or by registration and config.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum McpError {
    /// A message safe to show the caller verbatim. Keep it free of
    /// secrets, paths, SQL, and other users' data.
    Public(String),
    /// A failure whose detail must not reach the caller. The caller
    /// sees a generic message; this text is logged only.
    Internal(String),
    /// The caller asked for something that does not exist, or that
    /// they are not allowed to see. The two cases answer identically
    /// so existence is never leaked.
    NotFound(String),
    /// Registration or configuration is invalid. These are
    /// programmer errors, surfaced at startup, never to callers.
    Invalid(String),
}

impl McpError {
    /// An error whose message is shown to the caller.
    pub fn public(message: impl Into<String>) -> Self {
        Self::Public(message.into())
    }

    /// An error whose detail is logged, never shown.
    pub fn internal(message: impl Into<String>) -> Self {
        Self::Internal(message.into())
    }

    /// A missing or invisible item, named by kind (`"tool"`).
    pub fn not_found(kind: impl Into<String>) -> Self {
        Self::NotFound(kind.into())
    }

    /// Invalid registration or configuration.
    pub fn invalid(message: impl Into<String>) -> Self {
        Self::Invalid(message.into())
    }

    /// The message a caller may see. Internal detail is replaced.
    pub fn caller_message(&self) -> String {
        match self {
            Self::Public(message) => truncate(message, 1024),
            Self::Internal(_) | Self::Invalid(_) => {
                "The server could not complete the request.".to_owned()
            }
            Self::NotFound(kind) => format!("Unknown {kind}."),
        }
    }

    /// Whether the detail should be logged server-side.
    pub fn is_internal(&self) -> bool {
        matches!(self, Self::Internal(_) | Self::Invalid(_))
    }
}

impl fmt::Display for McpError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Public(message) => write!(f, "{message}"),
            Self::Internal(message) => write!(f, "internal error: {message}"),
            Self::NotFound(kind) => write!(f, "unknown {kind}"),
            Self::Invalid(message) => write!(f, "invalid: {message}"),
        }
    }
}

impl std::error::Error for McpError {}

impl From<serde_json::Error> for McpError {
    fn from(error: serde_json::Error) -> Self {
        // Serialization failures can embed values; keep them internal.
        Self::Internal(format!("json error: {error}"))
    }
}

/// Bound a caller-visible string so a handler cannot flood a client.
pub(crate) fn truncate(text: &str, max_chars: usize) -> String {
    if text.chars().count() <= max_chars {
        return text.to_owned();
    }
    let mut out: String = text.chars().take(max_chars).collect();
    out.push_str("...");
    out
}

/// Validate a tool or prompt name: 1 to 64 of `[A-Za-z0-9_-]`, the
/// shape MCP clients accept.
pub(crate) fn validate_name(kind: &str, name: &str) -> Result<(), McpError> {
    if name.is_empty()
        || name.len() > 64
        || !name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
    {
        return Err(McpError::invalid(format!(
            "{kind} name must be 1 to 64 characters of letters, digits, underscore, or hyphen"
        )));
    }
    Ok(())
}

/// Validate a scope string: bounded, no whitespace or controls.
pub(crate) fn validate_scope(scope: &str) -> Result<(), McpError> {
    if scope.is_empty()
        || scope.len() > 128
        || scope.chars().any(|c| c.is_whitespace() || c.is_control())
    {
        return Err(McpError::invalid(
            "scope must be 1 to 128 characters without whitespace",
        ));
    }
    Ok(())
}
