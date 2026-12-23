//! The MCP server: identity, registries, and protocol dispatch.
//!
//! [`McpServer`] owns one [`Tools`], one [`Resources`], and one
//! [`Prompts`] registry, plus the [`Limits`] and authentication
//! policy the transports enforce. It is not a builder with a
//! method per concept: you register on the registry that owns the
//! concept (`server.tools().add_typed(...)`), and the transports
//! ([`crate::StdioTransport`], the HTTP endpoint) only move bytes.
//!
//! Dispatch treats every message as hostile: size, nesting depth,
//! node count, batch size, and request rate are bounded before a
//! handler runs; handlers run with a timeout, a concurrency cap,
//! and panic isolation; results are size-capped; internal errors
//! reach the caller as one generic sentence.

use std::collections::HashMap;
use std::future::Future;
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};

use serde_json::{json, Value};
use tokio::sync::Semaphore;

use crate::auth::{Authenticator, Principal};
use crate::content::ToolResult;
use crate::error::McpError;
use crate::limits::Limits;
use crate::prompts::Prompts;
use crate::resources::Resources;
use crate::tools::{ToolContext, Tools};

/// Protocol revisions this server speaks, newest first.
pub const SUPPORTED_PROTOCOL_VERSIONS: &[&str] = &["2025-06-18", "2025-03-26", "2024-11-05"];

/// The revision offered when a client asks for one we do not speak.
pub const LATEST_PROTOCOL_VERSION: &str = "2025-06-18";

/// Per-connection protocol state, owned by the transport.
#[derive(Debug, Clone, Default)]
pub struct ConnectionState {
    pub initialized: bool,
    pub protocol_version: Option<String>,
}

/// One HTTP session, bound to the principal that opened it.
#[derive(Debug, Clone)]
struct Session {
    principal_id: String,
    state: ConnectionState,
    last_seen: Instant,
}

/// An MCP server for one application.
pub struct McpServer {
    name: String,
    version: String,
    instructions: Option<String>,
    tools: Tools,
    resources: Resources,
    prompts: Prompts,
    limits: Limits,
    authenticator: RwLock<Option<Arc<dyn Authenticator>>>,
    allow_unauthenticated_http: RwLock<bool>,
    allowed_origins: RwLock<Vec<String>>,
    stateless_http: RwLock<bool>,
    stdio_scopes: RwLock<Vec<String>>,
    sessions: Mutex<HashMap<String, Session>>,
    semaphore: Arc<Semaphore>,
    rate: Mutex<HashMap<String, (Instant, u32)>>,
}

impl McpServer {
    /// A server with the given identity, shown to clients in the
    /// initialize handshake. Use your application's name and
    /// version, not a person's.
    pub fn new(name: impl Into<String>, version: impl Into<String>) -> Self {
        let limits = Limits::default();
        Self {
            name: name.into(),
            version: version.into(),
            instructions: None,
            tools: Tools::new(),
            resources: Resources::new(),
            prompts: Prompts::new(),
            semaphore: Arc::new(Semaphore::new(limits.max_concurrent)),
            limits,
            authenticator: RwLock::new(None),
            allow_unauthenticated_http: RwLock::new(false),
            allowed_origins: RwLock::new(Vec::new()),
            stateless_http: RwLock::new(false),
            stdio_scopes: RwLock::new(vec!["*".to_owned()]),
            sessions: Mutex::new(HashMap::new()),
            rate: Mutex::new(HashMap::new()),
        }
    }

    /// Guidance shown to the model about how to use this server.
    /// Keep it short and free of secrets; every caller reads it.
    pub fn instructions(mut self, instructions: impl Into<String>) -> Self {
        self.instructions = Some(instructions.into());
        self
    }

    /// Replace the default limits. Validated here so a bad limit
    /// fails at startup.
    pub fn limits(mut self, limits: Limits) -> Result<Self, McpError> {
        limits.validate()?;
        self.semaphore = Arc::new(Semaphore::new(limits.max_concurrent));
        self.limits = limits;
        Ok(self)
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn version(&self) -> &str {
        &self.version
    }

    pub fn tools(&self) -> &Tools {
        &self.tools
    }

    pub fn resources(&self) -> &Resources {
        &self.resources
    }

    pub fn prompts(&self) -> &Prompts {
        &self.prompts
    }

    pub fn limits_ref(&self) -> &Limits {
        &self.limits
    }

    /// Set the HTTP authenticator. Without one, and without the
    /// explicit unauthenticated opt-in, the HTTP endpoint fails
    /// closed with 503 and serves nothing.
    pub fn set_authenticator(&self, authenticator: Arc<dyn Authenticator>) {
        *self
            .authenticator
            .write()
            .unwrap_or_else(|e| e.into_inner()) = Some(authenticator);
    }

    pub(crate) fn authenticator(&self) -> Option<Arc<dyn Authenticator>> {
        self.authenticator
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    /// Explicitly allow anonymous HTTP callers. They see only
    /// items that require no scope. Off by default; turning it on
    /// for a server with state-changing tools is on you.
    pub fn set_allow_unauthenticated_http(&self, allow: bool) {
        *self
            .allow_unauthenticated_http
            .write()
            .unwrap_or_else(|e| e.into_inner()) = allow;
    }

    pub fn allow_unauthenticated_http(&self) -> bool {
        *self
            .allow_unauthenticated_http
            .read()
            .unwrap_or_else(|e| e.into_inner())
    }

    /// Browser origins allowed to call the HTTP endpoint. A
    /// request carrying any other `Origin` is refused, which is
    /// the DNS-rebinding defence MCP requires of HTTP servers.
    /// Non-browser clients send no Origin and are unaffected.
    pub fn set_allowed_origins(&self, origins: Vec<String>) {
        *self
            .allowed_origins
            .write()
            .unwrap_or_else(|e| e.into_inner()) = origins;
    }

    pub(crate) fn origin_allowed(&self, origin: &str) -> bool {
        self.allowed_origins
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .any(|allowed| allowed == origin)
    }

    /// Serve HTTP without sessions: no `Mcp-Session-Id`, no
    /// handshake state, each POST independent. For load-balanced
    /// deployments. Authentication and per-tool scopes still
    /// apply to every request.
    pub fn set_stateless_http(&self, stateless: bool) {
        *self
            .stateless_http
            .write()
            .unwrap_or_else(|e| e.into_inner()) = stateless;
    }

    pub fn stateless_http(&self) -> bool {
        *self
            .stateless_http
            .read()
            .unwrap_or_else(|e| e.into_inner())
    }

    /// Narrow the scopes the local stdio caller holds. The default
    /// is every scope, because the process runs as the user who
    /// launched it.
    pub fn set_stdio_scopes(&self, scopes: Vec<String>) {
        *self.stdio_scopes.write().unwrap_or_else(|e| e.into_inner()) = scopes;
    }

    pub fn stdio_principal(&self) -> Principal {
        Principal::new(
            "stdio",
            self.stdio_scopes
                .read()
                .unwrap_or_else(|e| e.into_inner())
                .clone(),
        )
    }

    // -- sessions ---------------------------------------------------

    /// Open an HTTP session for a principal, returning its id.
    pub(crate) fn open_session(
        &self,
        principal: &Principal,
        state: ConnectionState,
    ) -> Option<String> {
        let mut sessions = self.sessions.lock().unwrap_or_else(|e| e.into_inner());
        let now = Instant::now();
        sessions
            .retain(|_, session| now.duration_since(session.last_seen) < self.limits.session_ttl);
        if sessions.len() >= self.limits.max_sessions {
            return None;
        }
        // One principal must not exhaust the global session pool
        // and lock every other caller out.
        let own = sessions
            .values()
            .filter(|session| session.principal_id == principal.id())
            .count();
        if own >= 100 {
            return None;
        }
        // Fail closed when OS randomness is unavailable, and never
        // overwrite a live session on an (astronomically unlikely)
        // id collision.
        let mut id = random_session_id()?;
        for _ in 0..3 {
            if !sessions.contains_key(&id) {
                break;
            }
            id = random_session_id()?;
        }
        if sessions.contains_key(&id) {
            return None;
        }
        sessions.insert(
            id.clone(),
            Session {
                principal_id: principal.id().to_owned(),
                state,
                last_seen: now,
            },
        );
        Some(id)
    }

    /// Load a session's state, only for its owning principal. A
    /// session id presented by anyone else is simply unknown.
    pub(crate) fn session_state(&self, id: &str, principal: &Principal) -> Option<ConnectionState> {
        let mut sessions = self.sessions.lock().unwrap_or_else(|e| e.into_inner());
        let session = sessions.get_mut(id)?;
        if session.principal_id != principal.id() {
            return None;
        }
        if Instant::now().duration_since(session.last_seen) >= self.limits.session_ttl {
            sessions.remove(id);
            return None;
        }
        session.last_seen = Instant::now();
        Some(session.state.clone())
    }

    pub(crate) fn save_session_state(&self, id: &str, state: ConnectionState) {
        let mut sessions = self.sessions.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(session) = sessions.get_mut(id) {
            session.state = state;
            session.last_seen = Instant::now();
        }
    }

    pub(crate) fn close_session(&self, id: &str, principal: &Principal) -> bool {
        let mut sessions = self.sessions.lock().unwrap_or_else(|e| e.into_inner());
        match sessions.get(id) {
            Some(session) if session.principal_id == principal.id() => {
                sessions.remove(id);
                true
            }
            _ => false,
        }
    }

    // -- dispatch ---------------------------------------------------

    /// Handle one raw message (single request, notification, or
    /// batch). Returns the response value, or `None` when the
    /// message was only notifications. Transports serialize it.
    pub async fn handle_message(
        &self,
        raw: &[u8],
        principal: &Principal,
        transport: &'static str,
        state: &mut ConnectionState,
    ) -> Option<Value> {
        if raw.len() > self.limits.max_message_bytes {
            return Some(error_response(
                Value::Null,
                -32600,
                "Message exceeds the size limit.",
            ));
        }
        if json_depth(raw) > self.limits.max_json_depth {
            return Some(error_response(
                Value::Null,
                -32600,
                "Message is nested too deeply.",
            ));
        }
        let parsed: Value = match serde_json::from_slice(raw) {
            Ok(value) => value,
            Err(_) => {
                return Some(error_response(Value::Null, -32700, "Parse error."));
            }
        };
        if count_nodes(&parsed, self.limits.max_json_nodes) > self.limits.max_json_nodes {
            return Some(error_response(
                Value::Null,
                -32600,
                "Message has too many values.",
            ));
        }

        match parsed {
            Value::Array(batch) => {
                if batch.is_empty() {
                    return Some(error_response(
                        Value::Null,
                        -32600,
                        "Invalid request: empty batch.",
                    ));
                }
                if batch.len() > self.limits.max_batch {
                    return Some(error_response(
                        Value::Null,
                        -32600,
                        "Batch exceeds the size limit.",
                    ));
                }
                let mut responses = Vec::new();
                for item in batch {
                    if let Some(response) = self.handle_one(item, principal, transport, state).await
                    {
                        responses.push(response);
                    }
                }
                if responses.is_empty() {
                    None
                } else {
                    Some(Value::Array(responses))
                }
            }
            single => self.handle_one(single, principal, transport, state).await,
        }
    }

    async fn handle_one(
        &self,
        message: Value,
        principal: &Principal,
        transport: &'static str,
        state: &mut ConnectionState,
    ) -> Option<Value> {
        let Some(object) = message.as_object() else {
            return Some(error_response(Value::Null, -32600, "Invalid request."));
        };
        let id = object.get("id").cloned();
        let is_notification = id.is_none();
        let id = id.unwrap_or(Value::Null);
        let id_valid = match &id {
            Value::Null | Value::String(_) => true,
            Value::Number(number) => number.is_i64() || number.is_u64(),
            _ => false,
        };
        if !id_valid {
            return Some(error_response(Value::Null, -32600, "Invalid request id."));
        }
        if let Value::String(text) = &id {
            if text.len() > 128 {
                return Some(error_response(Value::Null, -32600, "Invalid request id."));
            }
        }
        if object.get("jsonrpc").and_then(Value::as_str) != Some("2.0") {
            return reply(
                is_notification,
                error_response(id, -32600, "Invalid request."),
            );
        }
        let Some(method) = object.get("method").and_then(Value::as_str) else {
            return reply(
                is_notification,
                error_response(id, -32600, "Invalid request."),
            );
        };
        if method.len() > 128 {
            return reply(
                is_notification,
                error_response(id, -32600, "Invalid method."),
            );
        }
        let params = object.get("params").cloned().unwrap_or_else(|| json!({}));

        if method.starts_with("notifications/") {
            // Accepted and ignored, including notifications/initialized
            // and notifications/cancelled. Cancellation of a running
            // handler is bounded by the handler timeout instead.
            return None;
        }
        if is_notification {
            // A request-shaped message without an id is a
            // notification by JSON-RPC rules; never execute it.
            return None;
        }

        if !self.check_rate(principal) {
            return Some(error_response(id, -32000, "Rate limit exceeded."));
        }

        if method != "initialize" && method != "ping" && !state.initialized {
            return Some(error_response(
                id,
                -32002,
                "Server not initialized. Send initialize first.",
            ));
        }

        let result = match method {
            "initialize" => self.initialize(&params, state),
            "ping" => Ok(json!({})),
            "tools/list" => Ok(self.list_tools(principal, &params)),
            "tools/call" => self.call_tool(principal, transport, &params).await,
            "resources/list" => Ok(self.list_resources(principal, &params)),
            "resources/templates/list" => Ok(self.list_templates(principal, &params)),
            "resources/read" => self.read_resource(principal, transport, &params).await,
            "prompts/list" => Ok(self.list_prompts(principal, &params)),
            "prompts/get" => self.get_prompt(principal, transport, &params).await,
            "logging/setLevel" => Ok(json!({})),
            _ => {
                return Some(error_response(id, -32601, "Method not found."));
            }
        };

        match result {
            Ok(value) => {
                if serialized_len(&value) > self.limits.max_result_bytes {
                    // Handlers are capped individually; this is the
                    // backstop for list and handshake results.
                    return Some(error_response(
                        id,
                        -32603,
                        "The result exceeds the size limit.",
                    ));
                }
                Some(json!({"jsonrpc": "2.0", "id": id, "result": value}))
            }
            Err(rpc) => Some(error_response(id, rpc.code, &rpc.message)),
        }
    }

    fn initialize(&self, params: &Value, state: &mut ConnectionState) -> Result<Value, RpcError> {
        let requested = params
            .get("protocolVersion")
            .and_then(Value::as_str)
            .unwrap_or("");
        let negotiated = if SUPPORTED_PROTOCOL_VERSIONS.contains(&requested) {
            requested.to_owned()
        } else {
            LATEST_PROTOCOL_VERSION.to_owned()
        };
        state.initialized = true;
        state.protocol_version = Some(negotiated.clone());

        let mut capabilities = json!({});
        if !self.tools.is_empty() {
            capabilities["tools"] = json!({"listChanged": false});
        }
        if !self.resources.is_empty() {
            capabilities["resources"] = json!({"listChanged": false, "subscribe": false});
        }
        if !self.prompts.is_empty() {
            capabilities["prompts"] = json!({"listChanged": false});
        }
        let mut result = json!({
            "protocolVersion": negotiated,
            "capabilities": capabilities,
            "serverInfo": {"name": self.name, "version": self.version},
        });
        if let Some(instructions) = &self.instructions {
            result["instructions"] = json!(instructions);
        }
        Ok(result)
    }

    fn list_tools(&self, principal: &Principal, params: &Value) -> Value {
        let definitions = self.tools.visible(principal);
        let (page, next) = paginate(definitions, params, self.limits.page_size);
        let mut result = json!({
            "tools": page.iter().map(|tool| tool.to_json()).collect::<Vec<_>>(),
        });
        if let Some(cursor) = next {
            result["nextCursor"] = json!(cursor);
        }
        result
    }

    fn list_resources(&self, principal: &Principal, params: &Value) -> Value {
        let definitions = self.resources.visible(principal);
        let (page, next) = paginate(definitions, params, self.limits.page_size);
        let mut result = json!({
            "resources": page.iter().map(|r| r.to_json(false)).collect::<Vec<_>>(),
        });
        if let Some(cursor) = next {
            result["nextCursor"] = json!(cursor);
        }
        result
    }

    fn list_templates(&self, principal: &Principal, params: &Value) -> Value {
        let definitions = self.resources.visible_templates(principal);
        let (page, next) = paginate(definitions, params, self.limits.page_size);
        let mut result = json!({
            "resourceTemplates": page.iter().map(|r| r.to_json(true)).collect::<Vec<_>>(),
        });
        if let Some(cursor) = next {
            result["nextCursor"] = json!(cursor);
        }
        result
    }

    fn list_prompts(&self, principal: &Principal, params: &Value) -> Value {
        let definitions = self.prompts.visible(principal);
        let (page, next) = paginate(definitions, params, self.limits.page_size);
        let mut result = json!({
            "prompts": page.iter().map(|p| p.to_json()).collect::<Vec<_>>(),
        });
        if let Some(cursor) = next {
            result["nextCursor"] = json!(cursor);
        }
        result
    }

    async fn call_tool(
        &self,
        principal: &Principal,
        transport: &'static str,
        params: &Value,
    ) -> Result<Value, RpcError> {
        let name = params
            .get("name")
            .and_then(Value::as_str)
            .ok_or_else(|| RpcError::invalid_params("params.name is required"))?;
        let Some(tool) = self.tools.get(principal, name) else {
            return Err(RpcError::invalid_params("Unknown tool."));
        };
        let arguments = params
            .get("arguments")
            .cloned()
            .unwrap_or_else(|| json!({}));
        if !arguments.is_object() {
            return Err(RpcError::invalid_params(
                "params.arguments must be an object",
            ));
        }
        if let Err(errors) = tool.definition().input_schema.validate(&arguments) {
            return Ok(
                ToolResult::error(format!("Invalid arguments: {}", errors.join("; "))).to_json(),
            );
        }
        let context = ToolContext {
            principal: principal.clone(),
            transport,
        };
        let outcome = self
            .run_handler(async move { tool.call(context, arguments).await })
            .await;
        match outcome {
            Ok(result) => {
                let value = result.to_json();
                if serialized_len(&value) > self.limits.max_result_bytes {
                    log::warn!(
                        "mcp tool {name} result exceeded {} bytes; replaced with an error",
                        self.limits.max_result_bytes
                    );
                    return Ok(ToolResult::error(
                        "The tool result exceeds the size limit. Narrow the request.",
                    )
                    .to_json());
                }
                Ok(value)
            }
            Err(error) => Ok(ToolResult::error(error.caller_message()).to_json()),
        }
    }

    async fn read_resource(
        &self,
        principal: &Principal,
        transport: &'static str,
        params: &Value,
    ) -> Result<Value, RpcError> {
        let uri = params
            .get("uri")
            .and_then(Value::as_str)
            .ok_or_else(|| RpcError::invalid_params("params.uri is required"))?;
        let Some((handler, vars)) = self.resources.resolve(principal, uri) else {
            return Err(RpcError {
                code: -32002,
                message: "Resource not found.".to_owned(),
            });
        };
        let context = ToolContext {
            principal: principal.clone(),
            transport,
        };
        let outcome = self
            .run_handler(async move { handler(context, vars).await })
            .await;
        match outcome {
            Ok(contents) => {
                let value = json!({"contents": [contents.to_json()]});
                if serialized_len(&value) > self.limits.max_result_bytes {
                    return Err(RpcError::internal("The resource exceeds the size limit."));
                }
                Ok(value)
            }
            Err(McpError::NotFound(_)) => Err(RpcError {
                code: -32002,
                message: "Resource not found.".to_owned(),
            }),
            Err(error) => Err(RpcError::internal(&error.caller_message())),
        }
    }

    async fn get_prompt(
        &self,
        principal: &Principal,
        transport: &'static str,
        params: &Value,
    ) -> Result<Value, RpcError> {
        let name = params
            .get("name")
            .and_then(Value::as_str)
            .ok_or_else(|| RpcError::invalid_params("params.name is required"))?;
        let Some((definition, handler)) = self.prompts.get(principal, name) else {
            return Err(RpcError::invalid_params("Unknown prompt."));
        };
        let mut supplied = std::collections::BTreeMap::new();
        if let Some(arguments) = params.get("arguments") {
            let Some(object) = arguments.as_object() else {
                return Err(RpcError::invalid_params(
                    "params.arguments must be an object",
                ));
            };
            for (key, value) in object {
                let Some(text) = value.as_str() else {
                    return Err(RpcError::invalid_params(
                        "prompt argument values must be strings",
                    ));
                };
                supplied.insert(key.clone(), text.to_owned());
            }
        }
        if let Err(errors) = definition.validate_arguments(&supplied) {
            return Err(RpcError::invalid_params(&format!(
                "Invalid arguments: {}",
                errors.join("; ")
            )));
        }
        let context = ToolContext {
            principal: principal.clone(),
            transport,
        };
        let outcome = self
            .run_handler(async move { handler(context, supplied).await })
            .await;
        match outcome {
            Ok(result) => {
                let value = result.to_json();
                if serialized_len(&value) > self.limits.max_result_bytes {
                    return Err(RpcError::internal("The prompt exceeds the size limit."));
                }
                Ok(value)
            }
            Err(error) => Err(RpcError::internal(&error.caller_message())),
        }
    }

    /// Run a handler with the concurrency cap, timeout, and panic
    /// isolation. A panicking or hanging handler fails its own
    /// call, never the server.
    async fn run_handler<T, Fut>(&self, future: Fut) -> Result<T, McpError>
    where
        T: Send + 'static,
        Fut: Future<Output = Result<T, McpError>> + Send + 'static,
    {
        let permit = match tokio::time::timeout(
            self.limits.handler_timeout,
            self.semaphore.clone().acquire_owned(),
        )
        .await
        {
            Ok(Ok(permit)) => permit,
            _ => return Err(McpError::public("The server is busy. Try again shortly.")),
        };
        let mut task = tokio::spawn(async move {
            let _permit = permit;
            future.await
        });
        match tokio::time::timeout(self.limits.handler_timeout, &mut task).await {
            Ok(Ok(result)) => result,
            Ok(Err(join_error)) => {
                log::error!("mcp handler panicked: {join_error}");
                Err(McpError::internal("handler panicked"))
            }
            Err(_) => {
                // Stop the handler; a timed-out call must not keep
                // working, or hold its concurrency permit, unseen.
                task.abort();
                Err(McpError::public("The request timed out."))
            }
        }
    }

    fn check_rate(&self, principal: &Principal) -> bool {
        let limit = self.limits.rate_per_minute;
        if limit == 0 {
            return true;
        }
        let mut rate = self.rate.lock().unwrap_or_else(|e| e.into_inner());
        let now = Instant::now();
        if rate.len() >= 10_000 && !rate.contains_key(principal.id()) {
            rate.retain(|_, (start, _)| now.duration_since(*start) < Duration::from_secs(60));
            // Still full of live windows: evict the oldest so the
            // map itself stays bounded under many principals.
            while rate.len() >= 10_000 {
                let oldest = rate
                    .iter()
                    .min_by_key(|(_, (start, _))| *start)
                    .map(|(key, _)| key.clone());
                match oldest {
                    Some(key) => {
                        rate.remove(&key);
                    }
                    None => break,
                }
            }
        }
        let entry = rate.entry(principal.id().to_owned()).or_insert((now, 0));
        if now.duration_since(entry.0) >= Duration::from_secs(60) {
            *entry = (now, 0);
        }
        entry.1 += 1;
        entry.1 <= limit
    }
}

struct RpcError {
    code: i64,
    message: String,
}

impl RpcError {
    fn invalid_params(message: &str) -> Self {
        Self {
            code: -32602,
            message: message.to_owned(),
        }
    }

    fn internal(message: &str) -> Self {
        Self {
            code: -32603,
            message: message.to_owned(),
        }
    }
}

fn reply(is_notification: bool, response: Value) -> Option<Value> {
    if is_notification {
        None
    } else {
        Some(response)
    }
}

fn error_response(id: Value, code: i64, message: &str) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "error": {"code": code, "message": message},
    })
}

fn paginate<T>(items: Vec<T>, params: &Value, page_size: usize) -> (Vec<T>, Option<String>) {
    let offset = params
        .get("cursor")
        .and_then(Value::as_str)
        .and_then(|cursor| cursor.parse::<usize>().ok())
        .filter(|offset| *offset <= items.len())
        .unwrap_or(0);
    let total = items.len();
    let page: Vec<T> = items.into_iter().skip(offset).take(page_size).collect();
    let next = if offset + page.len() < total {
        Some((offset + page.len()).to_string())
    } else {
        None
    };
    (page, next)
}

fn serialized_len(value: &Value) -> usize {
    serde_json::to_string(value)
        .map(|s| s.len())
        .unwrap_or(usize::MAX)
}

/// Nesting depth of raw JSON, scanned before parsing so a deeply
/// nested message never reaches the recursive parser. Strings and
/// escapes are honoured.
pub(crate) fn json_depth(raw: &[u8]) -> usize {
    let mut depth = 0usize;
    let mut max_depth = 0usize;
    let mut in_string = false;
    let mut escaped = false;
    for byte in raw {
        if in_string {
            if escaped {
                escaped = false;
            } else if *byte == b'\\' {
                escaped = true;
            } else if *byte == b'"' {
                in_string = false;
            }
            continue;
        }
        match byte {
            b'"' => in_string = true,
            b'{' | b'[' => {
                depth += 1;
                max_depth = max_depth.max(depth);
            }
            b'}' | b']' => depth = depth.saturating_sub(1),
            _ => {}
        }
    }
    max_depth
}

/// Count JSON nodes iteratively, stopping past the cap.
fn count_nodes(value: &Value, cap: usize) -> usize {
    let mut count = 0usize;
    let mut stack = vec![value];
    while let Some(current) = stack.pop() {
        count += 1;
        if count > cap {
            return count;
        }
        match current {
            Value::Array(items) => stack.extend(items.iter()),
            Value::Object(object) => stack.extend(object.values()),
            _ => {}
        }
    }
    count
}

fn random_session_id() -> Option<String> {
    // Operating-system randomness on every platform (BCrypt on
    // Windows, getrandom(2) on Linux, ...). Fail closed: if the
    // OS source stays unavailable after retries, no session is
    // opened rather than issuing a predictable time/pid-seeded id.
    let mut bytes = [0u8; 32];
    for _ in 0..3 {
        if getrandom::fill(&mut bytes).is_ok() {
            return Some(bytes.iter().map(|byte| format!("{byte:02x}")).collect());
        }
    }
    log::error!("mcp could not obtain OS randomness for a session id; refusing the session");
    None
}
