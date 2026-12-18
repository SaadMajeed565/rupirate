//! Hard bounds on everything a caller can make the server do.
//!
//! Every MCP caller is treated as hostile: an agent, or anything
//! that can reach the endpoint, can send huge, deeply nested, or
//! rapid-fire messages and can ask tools to produce unbounded
//! output. [`Limits`] caps each of those. Defaults are sized for
//! ordinary tools; tighten them for expensive ones.

use std::time::Duration;

use crate::error::McpError;

/// Absolute ceilings. Configuration may lower a limit, never raise
/// it past these, so a stray env value cannot remove the bound.
pub const HARD_MAX_MESSAGE_BYTES: usize = 4 * 1024 * 1024;
pub const HARD_MAX_RESULT_BYTES: usize = 4 * 1024 * 1024;
pub const HARD_MAX_BATCH: usize = 64;
pub const HARD_MAX_JSON_DEPTH: usize = 128;
pub const HARD_MAX_SESSIONS: usize = 10_000;

/// Bounds applied to every message, call, and session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Limits {
    /// Largest single JSON-RPC message, in bytes (a whole batch
    /// counts as one message).
    pub max_message_bytes: usize,
    /// Largest serialized result (tool, resource, or prompt) in
    /// bytes. A larger result is replaced with an error, never
    /// truncated mid-value.
    pub max_result_bytes: usize,
    /// Most requests in one JSON-RPC batch array.
    pub max_batch: usize,
    /// Deepest JSON nesting accepted in a message.
    pub max_json_depth: usize,
    /// Most JSON nodes (values) accepted in one message.
    pub max_json_nodes: usize,
    /// Longest a single tool, resource, or prompt handler may run.
    pub handler_timeout: Duration,
    /// Most handlers running at once across all callers. Extra
    /// calls wait up to the handler timeout, then fail.
    pub max_concurrent: usize,
    /// Most requests per principal per minute. `0` disables the
    /// limiter; the HTTP route is also throttled by the framework.
    pub rate_per_minute: u32,
    /// How long an HTTP session may idle before it expires.
    pub session_ttl: Duration,
    /// Most live HTTP sessions kept at once.
    pub max_sessions: usize,
    /// Most tools, resources, or prompts returned in one list page.
    pub page_size: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            max_message_bytes: 256 * 1024,
            max_result_bytes: 256 * 1024,
            max_batch: 16,
            max_json_depth: 64,
            max_json_nodes: 10_000,
            handler_timeout: Duration::from_secs(30),
            max_concurrent: 32,
            rate_per_minute: 300,
            session_ttl: Duration::from_secs(30 * 60),
            max_sessions: 1024,
            page_size: 100,
        }
    }
}

impl Limits {
    /// Check every bound is usable, clamping nothing: an invalid
    /// limit is a startup error, not a silent surprise.
    pub fn validate(&self) -> Result<(), McpError> {
        let bad = |name: &str| McpError::invalid(format!("limit {name} is out of range"));
        if self.max_message_bytes < 1024 || self.max_message_bytes > HARD_MAX_MESSAGE_BYTES {
            return Err(bad("max_message_bytes"));
        }
        if self.max_result_bytes < 1024 || self.max_result_bytes > HARD_MAX_RESULT_BYTES {
            return Err(bad("max_result_bytes"));
        }
        if self.max_batch == 0 || self.max_batch > HARD_MAX_BATCH {
            return Err(bad("max_batch"));
        }
        if self.max_json_depth < 4 || self.max_json_depth > HARD_MAX_JSON_DEPTH {
            return Err(bad("max_json_depth"));
        }
        if self.max_json_nodes < 16 || self.max_json_nodes > 1_000_000 {
            return Err(bad("max_json_nodes"));
        }
        if self.handler_timeout < Duration::from_millis(10)
            || self.handler_timeout > Duration::from_secs(600)
        {
            return Err(bad("handler_timeout"));
        }
        if self.max_concurrent == 0 || self.max_concurrent > 1024 {
            return Err(bad("max_concurrent"));
        }
        if self.session_ttl < Duration::from_secs(10)
            || self.session_ttl > Duration::from_secs(24 * 3600)
        {
            return Err(bad("session_ttl"));
        }
        if self.max_sessions == 0 || self.max_sessions > HARD_MAX_SESSIONS {
            return Err(bad("max_sessions"));
        }
        if self.page_size == 0 || self.page_size > 1000 {
            return Err(bad("page_size"));
        }
        Ok(())
    }
}
