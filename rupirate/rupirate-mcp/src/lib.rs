//! MCP: Model Context Protocol servers for Laravel Rust.
//!
//! Expose your application to AI agents as tools they can call,
//! resources they can read, and prompts they can render, over
//! stdio for local clients and Streamable HTTP for remote ones,
//! built on the framework's routing, throttle, body limit, and
//! console.
//!
//! ```ignore
//! Application::configure().with_providers(|providers| {
//!     providers.add(rupirate::mcp::McpServiceProvider);
//! })
//! ```
//!
//! Register what agents may use on the injected [`McpServer`]
//! from your own provider's `boot`, set `MCP_TOKEN`, and point
//! clients at `POST /mcp` or `cargo run -- mcp:serve`.
//!
//! The pieces, one concept per type:
//!
//! - [`McpServiceProvider`] wires the package into an application.
//! - [`McpServer`] is the server identity plus its registries.
//! - [`Tools`], [`Resources`], and [`Prompts`] are the registries,
//!   one per MCP concept; [`ToolDefinition`],
//!   [`ResourceDefinition`], and [`PromptDefinition`] declare each
//!   item, its schema, and the scopes it requires.
//! - [`InputSchema`] and [`Property`] declare tool arguments; the
//!   schema is advertised to clients and enforced on every call.
//! - [`Principal`], [`Authenticator`], and [`BearerTokens`] are
//!   authentication and authorization: who is calling, and what
//!   their scopes allow them to see or call.
//! - [`StdioTransport`] and [`HttpTransport`] move bytes; neither
//!   knows what a tool is.
//! - [`Limits`] bounds every message, call, result, and session.
//! - [`McpClient`] is an in-memory client for your tests.
//!
//! Safety is the design centre. Every caller is treated as
//! hostile: HTTP fails closed until authentication is configured,
//! items a caller may not use are invisible in lists and
//! indistinguishable from missing in calls, arguments are
//! validated against bounds, handlers run with timeouts and panic
//! isolation, and internal errors never leak detail. Content you
//! return becomes model context, so untrusted text inside a
//! resource or prompt can be read as instruction; the
//! documentation covers that responsibility plainly.

#![forbid(unsafe_code)]

pub mod auth;
pub mod commands;
pub mod config;
pub mod content;
pub mod error;
pub mod http;
pub mod limits;
pub mod prompts;
pub mod provider;
pub mod resources;
pub mod schema;
pub mod server;
pub mod stdio;
pub mod testing;
pub mod tools;

pub use auth::{Authenticator, BearerTokens, Credentials, Principal, TokenLookup};
pub use config::McpConfig;
pub use content::{Content, PromptMessage, PromptResult, PromptRole, ResourceContents, ToolResult};
pub use error::McpError;
pub use http::{HttpRequest, HttpResponse, HttpTransport};
pub use limits::Limits;
pub use prompts::{PromptArgument, PromptDefinition, Prompts};
pub use provider::McpServiceProvider;
pub use resources::{ResourceDefinition, Resources};
pub use schema::{InputSchema, Property};
pub use server::{
    ConnectionState, McpServer, LATEST_PROTOCOL_VERSION, SUPPORTED_PROTOCOL_VERSIONS,
};
pub use stdio::StdioTransport;
pub use testing::McpClient;
pub use tools::{Tool, ToolAnnotations, ToolContext, ToolDefinition, Tools};
