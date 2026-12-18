//! Configuration, read from the environment.
//!
//! The safe defaults are the point: HTTP is registered but fails
//! closed until `MCP_TOKEN` (or a custom authenticator) is set,
//! anonymous HTTP is off, and every bound has a ceiling the
//! environment cannot raise past.

use std::sync::Arc;
use std::time::Duration;

use laravel::config::Section;

use crate::auth::BearerTokens;
use crate::error::McpError;
use crate::limits::Limits;
use crate::server::McpServer;

/// Configuration for the MCP package. There is deliberately no
/// `Debug` implementation: the section holds the bearer token.
#[derive(Clone, Section)]
pub struct McpConfig {
    /// Server name shown to clients in the handshake.
    #[env("MCP_SERVER_NAME", default = "rupirate-mcp")]
    pub server_name: String,

    /// Server version shown to clients.
    #[env("MCP_SERVER_VERSION", default = "0.1.0")]
    pub server_version: String,

    /// Guidance shown to the model. Empty sends none. Every
    /// caller reads this; keep secrets out.
    #[env("MCP_INSTRUCTIONS", default = "")]
    pub instructions: String,

    /// Path the HTTP endpoint is registered on.
    #[env("MCP_PATH", default = "/mcp")]
    pub path: String,

    /// Whether the provider registers the HTTP endpoint. Stdio
    /// (`mcp:serve`) is always available.
    #[env("MCP_HTTP_ENABLED", default = true)]
    pub http_enabled: bool,

    /// Bearer token for HTTP callers, at least 16 characters.
    /// Empty means no token authentication; with no custom
    /// authenticator either, the endpoint fails closed with 503.
    #[env("MCP_TOKEN", default = "")]
    pub token: String,

    /// Comma-separated scopes the `MCP_TOKEN` principal holds.
    /// Default is every scope; narrow it when the token is shared.
    #[env("MCP_TOKEN_SCOPES", default = "*")]
    pub token_scopes: String,

    /// Allow anonymous HTTP callers, who see only items that
    /// require no scope. Off by default.
    #[env("MCP_ALLOW_UNAUTHENTICATED_HTTP", default = false)]
    pub allow_unauthenticated_http: bool,

    /// Comma-separated browser origins allowed to call the HTTP
    /// endpoint. Any other `Origin` header is refused.
    #[env("MCP_ALLOWED_ORIGINS", default = "")]
    pub allowed_origins: String,

    /// Serve HTTP without sessions, for load-balanced deploys.
    #[env("MCP_STATELESS", default = false)]
    pub stateless: bool,

    /// Comma-separated scopes for the local stdio caller.
    #[env("MCP_STDIO_SCOPES", default = "*")]
    pub stdio_scopes: String,

    /// Largest single message, in bytes.
    #[env("MCP_MAX_MESSAGE_BYTES", default = 262144)]
    pub max_message_bytes: usize,

    /// Largest serialized result, in bytes.
    #[env("MCP_MAX_RESULT_BYTES", default = 262144)]
    pub max_result_bytes: usize,

    /// Most requests in one batch.
    #[env("MCP_MAX_BATCH", default = 16)]
    pub max_batch: usize,

    /// How long one handler may run, in seconds.
    #[env("MCP_HANDLER_TIMEOUT_SECONDS", default = 30)]
    pub handler_timeout_seconds: u64,

    /// Most handlers running at once.
    #[env("MCP_MAX_CONCURRENT", default = 32)]
    pub max_concurrent: usize,

    /// Most requests per principal per minute. `0` disables.
    #[env("MCP_RATE_PER_MINUTE", default = 300)]
    pub rate_per_minute: u32,

    /// HTTP session idle lifetime, in seconds.
    #[env("MCP_SESSION_TTL_SECONDS", default = 1800)]
    pub session_ttl_seconds: u64,

    /// HTTP requests per minute per client IP, enforced by the
    /// framework throttle on the route.
    #[env("MCP_HTTP_THROTTLE_PER_MINUTE", default = 120)]
    pub http_throttle_per_minute: u32,
}

impl McpConfig {
    /// The endpoint path, validated: absolute, no query, fragment,
    /// whitespace, or route parameters.
    pub fn endpoint_path(&self) -> Result<String, McpError> {
        let path = self.path.trim();
        if !path.starts_with('/')
            || path.len() > 256
            || path.contains("//")
            || path.chars().any(|c| {
                c.is_control()
                    || c.is_whitespace()
                    || matches!(c, '?' | '#' | '*' | '{' | '}' | '\\')
            })
        {
            return Err(McpError::invalid(
                "MCP_PATH must be an absolute path without query or fragment",
            ));
        }
        Ok(path.to_owned())
    }

    pub fn limits(&self) -> Result<Limits, McpError> {
        let limits = Limits {
            max_message_bytes: self.max_message_bytes,
            max_result_bytes: self.max_result_bytes,
            max_batch: self.max_batch,
            handler_timeout: Duration::from_secs(self.handler_timeout_seconds),
            max_concurrent: self.max_concurrent,
            rate_per_minute: self.rate_per_minute,
            session_ttl: Duration::from_secs(self.session_ttl_seconds),
            ..Limits::default()
        };
        limits.validate()?;
        Ok(limits)
    }

    /// Build the server this configuration describes, with token
    /// authentication wired when `MCP_TOKEN` is set.
    pub fn server(&self) -> Result<McpServer, McpError> {
        if self.server_name.trim().is_empty() || self.server_name.len() > 128 {
            return Err(McpError::invalid(
                "MCP_SERVER_NAME must be 1 to 128 characters",
            ));
        }
        if self.instructions.len() > 8192 {
            return Err(McpError::invalid(
                "MCP_INSTRUCTIONS must be at most 8192 characters",
            ));
        }
        if self.http_throttle_per_minute == 0 || self.http_throttle_per_minute > 100_000 {
            return Err(McpError::invalid(
                "MCP_HTTP_THROTTLE_PER_MINUTE must be 1 to 100000",
            ));
        }
        let mut server = McpServer::new(self.server_name.clone(), self.server_version.clone())
            .limits(self.limits()?)?;
        if !self.instructions.trim().is_empty() {
            server = server.instructions(self.instructions.clone());
        }
        server.set_allow_unauthenticated_http(self.allow_unauthenticated_http);
        server.set_stateless_http(self.stateless);
        server.set_allowed_origins(split_list(&self.allowed_origins));
        server.set_stdio_scopes(split_list(&self.stdio_scopes));
        if !self.token.is_empty() {
            let tokens = BearerTokens::new();
            tokens.add(
                self.token.clone(),
                "mcp-token",
                split_list(&self.token_scopes),
            )?;
            server.set_authenticator(Arc::new(tokens));
        }
        Ok(server)
    }
}

fn split_list(value: &str) -> Vec<String> {
    value
        .split(',')
        .map(str::trim)
        .filter(|item| !item.is_empty())
        .map(str::to_owned)
        .collect()
}
