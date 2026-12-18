//! An in-memory MCP client for your tests.
//!
//! [`McpClient`] speaks the protocol to a server directly, with a
//! principal you choose, so a test can prove what each caller can
//! see and call without HTTP or a subprocess. It is the same
//! dispatch the transports use, bounds included.

use std::sync::Arc;

use serde_json::{json, Value};

use crate::auth::Principal;
use crate::server::{ConnectionState, McpServer};

/// A protocol-level test client bound to one principal.
pub struct McpClient {
    server: Arc<McpServer>,
    principal: Principal,
    state: ConnectionState,
    next_id: u64,
}

impl McpClient {
    pub fn new(server: Arc<McpServer>, principal: Principal) -> Self {
        Self {
            server,
            principal,
            state: ConnectionState::default(),
            next_id: 1,
        }
    }

    /// Send one request and return the full JSON-RPC response.
    pub async fn request(&mut self, method: &str, params: Value) -> Value {
        let id = self.next_id;
        self.next_id += 1;
        let message = json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": method,
            "params": params,
        });
        self.send_raw(message.to_string().as_bytes())
            .await
            .unwrap_or_else(|| json!({"error": {"message": "no response"}}))
    }

    /// Send raw bytes, for malformed-message tests.
    pub async fn send_raw(&mut self, raw: &[u8]) -> Option<Value> {
        self.server
            .handle_message(raw, &self.principal, "test", &mut self.state)
            .await
    }

    /// Run the initialize handshake.
    pub async fn initialize(&mut self) -> Value {
        self.request(
            "initialize",
            json!({
                "protocolVersion": "2025-06-18",
                "capabilities": {},
                "clientInfo": {"name": "rupirate-mcp-test", "version": "0.1.0"},
            }),
        )
        .await
    }

    pub async fn list_tools(&mut self) -> Value {
        self.request("tools/list", json!({})).await
    }

    pub async fn call_tool(&mut self, name: &str, arguments: Value) -> Value {
        self.request("tools/call", json!({"name": name, "arguments": arguments}))
            .await
    }

    pub async fn read_resource(&mut self, uri: &str) -> Value {
        self.request("resources/read", json!({"uri": uri})).await
    }

    pub async fn get_prompt(&mut self, name: &str, arguments: Value) -> Value {
        self.request("prompts/get", json!({"name": name, "arguments": arguments}))
            .await
    }
}
