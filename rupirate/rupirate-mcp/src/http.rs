//! The Streamable HTTP transport: one endpoint, POST for
//! messages, DELETE to end a session.
//!
//! The provider registers this on `POST /mcp` by default, behind
//! the framework throttle and body limit. Authentication is
//! fail-closed: with no authenticator configured and no explicit
//! anonymous opt-in, every request answers 503 and no tool is
//! reachable. A request with a browser `Origin` that is not
//! allowlisted is refused before authentication, which is the
//! DNS-rebinding defence the MCP specification requires.
//!
//! Sessions: `initialize` returns an `Mcp-Session-Id` header;
//! later requests must present it, and it is bound to the
//! principal that opened it. Stateless mode skips sessions for
//! load-balanced deployments. Server-initiated SSE streams are
//! not offered: `GET` answers 405, which the specification
//! permits, and clients fall back to request-response.

use std::sync::Arc;

use laravel::container::Inject;
use laravel::http::{Request, Response, StatusCode};
use serde_json::{json, Value};

use crate::auth::{Credentials, Principal};
use crate::server::{ConnectionState, McpServer, SUPPORTED_PROTOCOL_VERSIONS};

/// A transport-level HTTP request, framework-free so the rules
/// are testable without booting an application.
#[derive(Clone, Default)]
pub struct HttpRequest {
    pub method: String,
    pub authorization: Option<String>,
    pub origin: Option<String>,
    pub session_id: Option<String>,
    pub protocol_version: Option<String>,
    pub client_ip: Option<String>,
    pub body: Vec<u8>,
}

impl std::fmt::Debug for HttpRequest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // Authorization, the session id (itself a credential), and
        // the body (tool arguments) must never reach logs via Debug.
        f.debug_struct("HttpRequest")
            .field("method", &self.method)
            .field(
                "authorization",
                &self.authorization.as_ref().map(|_| "[redacted]"),
            )
            .field("origin", &self.origin)
            .field(
                "session_id",
                &self.session_id.as_ref().map(|_| "[redacted]"),
            )
            .field("protocol_version", &self.protocol_version)
            .field("client_ip", &self.client_ip)
            .field("body", &format_args!("[{} bytes]", self.body.len()))
            .finish()
    }
}

/// A transport-level HTTP response.
#[derive(Debug, Clone, PartialEq)]
pub struct HttpResponse {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: String,
}

impl HttpResponse {
    fn json(status: u16, value: Value) -> Self {
        Self {
            status,
            headers: vec![("content-type".to_owned(), "application/json".to_owned())],
            body: value.to_string(),
        }
    }

    fn error(status: u16, code: i64, message: &str) -> Self {
        Self::json(
            status,
            json!({
                "jsonrpc": "2.0",
                "id": null,
                "error": {"code": code, "message": message},
            }),
        )
    }

    fn header(mut self, name: &str, value: impl Into<String>) -> Self {
        self.headers.push((name.to_owned(), value.into()));
        self
    }
}

/// Serves one server over HTTP requests.
pub struct HttpTransport {
    server: Arc<McpServer>,
}

impl HttpTransport {
    pub fn new(server: Arc<McpServer>) -> Self {
        Self { server }
    }

    /// Handle one HTTP request end to end: origin, authentication,
    /// session, then protocol dispatch.
    pub async fn handle(&self, request: HttpRequest) -> HttpResponse {
        if let Some(origin) = &request.origin {
            if !self.server.origin_allowed(origin) {
                log::warn!("mcp http refused a non-allowlisted origin");
                return HttpResponse::error(403, -32000, "Origin not allowed.");
            }
        }

        let principal = match self.authenticate(&request).await {
            Ok(Some(principal)) => principal,
            Ok(None) => {
                return HttpResponse::error(401, -32000, "Authentication required.")
                    .header("www-authenticate", "Bearer");
            }
            Err(response) => return response,
        };

        match request.method.as_str() {
            "POST" => self.post(request, principal).await,
            "DELETE" => self.delete(request, principal),
            "GET" => HttpResponse::error(
                405,
                -32000,
                "Server-initiated streams are not offered. POST messages instead.",
            )
            .header("allow", "POST, DELETE"),
            _ => HttpResponse::error(405, -32000, "Method not allowed.")
                .header("allow", "POST, DELETE"),
        }
    }

    async fn authenticate(&self, request: &HttpRequest) -> Result<Option<Principal>, HttpResponse> {
        let Some(authenticator) = self.server.authenticator() else {
            if self.server.allow_unauthenticated_http() {
                return Ok(Some(Principal::anonymous()));
            }
            // Fail closed: no authenticator, no service. This is
            // the default state until MCP_TOKEN or a custom
            // authenticator is configured.
            log::warn!("mcp http refused: no authenticator configured");
            return Err(HttpResponse::error(
                503,
                -32000,
                "MCP authentication is not configured.",
            ));
        };
        let bearer_token = request
            .authorization
            .as_deref()
            .and_then(parse_bearer)
            .map(str::to_owned);
        let credentials = Credentials {
            bearer_token,
            client_ip: request.client_ip.clone(),
        };
        match authenticator.authenticate(&credentials).await {
            Ok(principal) => Ok(principal),
            Err(error) => {
                log::error!("mcp authenticator failed: {error}");
                Err(HttpResponse::error(
                    503,
                    -32000,
                    "Authentication is unavailable.",
                ))
            }
        }
    }

    async fn post(&self, request: HttpRequest, principal: Principal) -> HttpResponse {
        if let Some(version) = &request.protocol_version {
            if !SUPPORTED_PROTOCOL_VERSIONS.contains(&version.as_str()) {
                return HttpResponse::error(400, -32600, "Unsupported MCP-Protocol-Version.");
            }
        }
        if request.body.len() > self.server.limits_ref().max_message_bytes {
            return HttpResponse::error(413, -32600, "Message exceeds the size limit.");
        }
        let is_initialize = is_initialize_message(&request.body);

        if self.server.stateless_http() {
            let mut state = ConnectionState {
                initialized: true,
                protocol_version: request.protocol_version.clone(),
            };
            return self.dispatch(request.body, &principal, &mut state).await;
        }

        if is_initialize {
            let mut state = ConnectionState::default();
            let response = self.dispatch(request.body, &principal, &mut state).await;
            if response.status != 200 {
                return response;
            }
            return match self.server.open_session(&principal, state) {
                Some(session_id) => response.header("mcp-session-id", session_id),
                None => HttpResponse::error(503, -32000, "Too many sessions. Try again shortly."),
            };
        }

        let Some(session_id) = request.session_id.as_deref() else {
            return HttpResponse::error(
                400,
                -32000,
                "Missing Mcp-Session-Id. Send initialize first.",
            );
        };
        let Some(mut state) = self.server.session_state(session_id, &principal) else {
            return HttpResponse::error(404, -32000, "Session not found. Initialize again.");
        };
        let response = self.dispatch(request.body, &principal, &mut state).await;
        self.server.save_session_state(session_id, state);
        response
    }

    fn delete(&self, request: HttpRequest, principal: Principal) -> HttpResponse {
        if self.server.stateless_http() {
            return HttpResponse {
                status: 204,
                headers: Vec::new(),
                body: String::new(),
            };
        }
        match request.session_id.as_deref() {
            Some(session_id) if self.server.close_session(session_id, &principal) => HttpResponse {
                status: 204,
                headers: Vec::new(),
                body: String::new(),
            },
            _ => HttpResponse::error(404, -32000, "Session not found."),
        }
    }

    async fn dispatch(
        &self,
        body: Vec<u8>,
        principal: &Principal,
        state: &mut ConnectionState,
    ) -> HttpResponse {
        match self
            .server
            .handle_message(&body, principal, "http", state)
            .await
        {
            Some(response) => HttpResponse::json(200, response),
            None => HttpResponse {
                status: 202,
                headers: Vec::new(),
                body: String::new(),
            },
        }
    }
}

fn parse_bearer(authorization: &str) -> Option<&str> {
    let (scheme, token) = authorization.split_once(' ')?;
    if !scheme.eq_ignore_ascii_case("bearer") {
        return None;
    }
    let token = token.trim();
    if token.is_empty() || token.len() > 4096 || token.chars().any(|c| c.is_control()) {
        return None;
    }
    Some(token)
}

/// Whether a message is a single initialize request. Batches
/// cannot open a session.
fn is_initialize_message(body: &[u8]) -> bool {
    serde_json::from_slice::<Value>(body)
        .ok()
        .and_then(|value| {
            value
                .get("method")
                .and_then(Value::as_str)
                .map(|method| method == "initialize")
        })
        .unwrap_or(false)
}

// -- framework handlers ---------------------------------------------

fn to_http_request(method: &str, request: &Request) -> HttpRequest {
    HttpRequest {
        method: method.to_owned(),
        authorization: request.header("authorization").map(str::to_owned),
        origin: request.header("origin").map(str::to_owned),
        session_id: request.header("mcp-session-id").map(str::to_owned),
        protocol_version: request.header("mcp-protocol-version").map(str::to_owned),
        client_ip: Some(request.ip().to_string()),
        body: request
            .content()
            .map(|bytes| bytes.to_vec())
            .unwrap_or_default(),
    }
}

fn to_response(response: HttpResponse) -> Response {
    let status = StatusCode::from_u16(response.status).unwrap_or(StatusCode::OK);
    let mut built = Response::new(response.body).with_status(status);
    for (name, value) in response.headers {
        built = built.with_header(name, value);
    }
    built.with_header("cache-control", "no-store")
}

/// `POST /mcp`: one JSON-RPC message or batch.
pub async fn post(server: Inject<McpServer>, request: Request) -> laravel::Result<Response> {
    let transport = HttpTransport::new(Arc::from(server));
    Ok(to_response(
        transport.handle(to_http_request("POST", &request)).await,
    ))
}

/// `GET /mcp`: no server-initiated stream; answers 405.
pub async fn get(server: Inject<McpServer>, request: Request) -> laravel::Result<Response> {
    let transport = HttpTransport::new(Arc::from(server));
    Ok(to_response(
        transport.handle(to_http_request("GET", &request)).await,
    ))
}

/// `DELETE /mcp`: end the session.
pub async fn delete(server: Inject<McpServer>, request: Request) -> laravel::Result<Response> {
    let transport = HttpTransport::new(Arc::from(server));
    Ok(to_response(
        transport.handle(to_http_request("DELETE", &request)).await,
    ))
}
