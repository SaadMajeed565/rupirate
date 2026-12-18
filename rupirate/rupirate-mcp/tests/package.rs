use std::sync::Arc;

use laravel::testing::MakesHttpRequests;
use laravel::Application;
use rupirate_mcp::{
    BearerTokens, HttpRequest, HttpTransport, InputSchema, McpClient, McpServer,
    McpServiceProvider, Principal, PromptArgument, PromptDefinition, PromptMessage, PromptResult,
    Property, ResourceContents, ResourceDefinition, StdioTransport, ToolAnnotations,
    ToolDefinition, ToolResult,
};
use serde::Deserialize;
use serde_json::{json, Value};

const TOKEN: &str = "test-token-0123456789abcdef";

#[derive(Deserialize)]
struct SearchArgs {
    query: String,
    limit: Option<u32>,
}

fn server() -> Arc<McpServer> {
    let server = McpServer::new("orders-app", "1.2.3")
        .instructions("Use search_orders before refund_order.");
    server
        .tools()
        .add_typed(
            ToolDefinition::new("search_orders", "Search orders by text")
                .input_schema(
                    InputSchema::object()
                        .required("query", Property::string().max_length(200))
                        .property("limit", Property::integer().minimum(1.0).maximum(50.0)),
                )
                .requires("orders:read")
                .annotations(ToolAnnotations::read_only()),
            |context, args: SearchArgs| async move {
                Ok(ToolResult::json(json!({
                    "query": args.query,
                    "limit": args.limit.unwrap_or(10),
                    "caller": context.principal.id(),
                })))
            },
        )
        .unwrap();
    server
        .tools()
        .add_typed(
            ToolDefinition::new("refund_order", "Refund an order")
                .input_schema(
                    InputSchema::object().required("order_id", Property::string().max_length(64)),
                )
                .requires("orders:write")
                .annotations(ToolAnnotations::destructive()),
            |_context, args: serde_json::Value| async move {
                let _ = args;
                Ok(ToolResult::text("refunded"))
            },
        )
        .unwrap();
    server
        .resources()
        .add(
            ResourceDefinition::new("app://about", "about")
                .description("About this application")
                .requires("orders:read"),
            |_context| async { Ok(ResourceContents::text("app://about", "Orders app.")) },
        )
        .unwrap();
    server
        .resources()
        .add_template(
            ResourceDefinition::new("orders://{id}", "order")
                .mime_type("application/json")
                .requires("orders:read"),
            |_context, vars| async move {
                let id = vars.get("id").cloned().unwrap_or_default();
                Ok(ResourceContents::json(
                    format!("orders://{id}"),
                    json!({"id": id, "status": "paid"}),
                ))
            },
        )
        .unwrap();
    server
        .prompts()
        .add(
            PromptDefinition::new("summarize_order", "Summarize one order")
                .argument(PromptArgument::required("order_id").max_length(64))
                .requires("orders:read"),
            |_context, args| async move {
                let id = args.get("order_id").cloned().unwrap_or_default();
                Ok(PromptResult::new(vec![PromptMessage::user(format!(
                    "Summarize order {id}."
                ))]))
            },
        )
        .unwrap();
    Arc::new(server)
}

fn reader() -> Principal {
    Principal::new("agent-reader", ["orders:read"])
}

#[tokio::test]
async fn handshake_negotiates_and_advertises_capabilities() {
    let mut client = McpClient::new(server(), reader());
    let response = client.initialize().await;
    let result = &response["result"];
    assert_eq!(result["protocolVersion"], "2025-06-18");
    assert_eq!(result["serverInfo"]["name"], "orders-app");
    assert!(result["capabilities"]["tools"].is_object());
    assert!(result["capabilities"]["resources"].is_object());
    assert!(result["capabilities"]["prompts"].is_object());
    assert!(result["instructions"]
        .as_str()
        .unwrap()
        .contains("search_orders"));
}

#[tokio::test]
async fn unknown_protocol_version_falls_back_to_latest() {
    let mut client = McpClient::new(server(), reader());
    let response = client
        .request(
            "initialize",
            json!({"protocolVersion": "1999-01-01", "capabilities": {}, "clientInfo": {"name": "x", "version": "1"}}),
        )
        .await;
    assert_eq!(response["result"]["protocolVersion"], "2025-06-18");
}

#[tokio::test]
async fn tools_are_filtered_by_scope_and_calls_are_typed() {
    let mut client = McpClient::new(server(), reader());
    client.initialize().await;
    let list = client.list_tools().await;
    let tools = list["result"]["tools"].as_array().unwrap();
    assert_eq!(tools.len(), 1, "refund_order must be invisible: {list}");
    assert_eq!(tools[0]["name"], "search_orders");
    assert_eq!(tools[0]["inputSchema"]["required"][0], "query");
    assert_eq!(tools[0]["annotations"]["readOnlyHint"], true);

    let call = client
        .call_tool("search_orders", json!({"query": "shoes", "limit": 5}))
        .await;
    assert_eq!(call["result"]["isError"], false);
    assert_eq!(call["result"]["structuredContent"]["query"], "shoes");
    assert_eq!(
        call["result"]["structuredContent"]["caller"],
        "agent-reader"
    );
}

#[tokio::test]
async fn forbidden_and_missing_tools_answer_identically() {
    let mut client = McpClient::new(server(), reader());
    client.initialize().await;
    let forbidden = client
        .call_tool("refund_order", json!({"order_id": "1"}))
        .await;
    let missing = client.call_tool("no_such_tool", json!({})).await;
    assert_eq!(forbidden["error"]["code"], missing["error"]["code"]);
    assert_eq!(forbidden["error"]["message"], missing["error"]["message"]);
}

#[tokio::test]
async fn resources_and_prompts_round_trip() {
    let mut client = McpClient::new(server(), reader());
    client.initialize().await;

    let list = client.request("resources/list", json!({})).await;
    assert_eq!(list["result"]["resources"][0]["uri"], "app://about");
    let templates = client.request("resources/templates/list", json!({})).await;
    assert_eq!(
        templates["result"]["resourceTemplates"][0]["uriTemplate"],
        "orders://{id}"
    );

    let read = client.read_resource("orders://42").await;
    assert_eq!(read["result"]["contents"][0]["uri"], "orders://42");
    assert!(read["result"]["contents"][0]["text"]
        .as_str()
        .unwrap()
        .contains("paid"));

    let prompt = client
        .get_prompt("summarize_order", json!({"order_id": "42"}))
        .await;
    assert_eq!(prompt["result"]["messages"][0]["role"], "user");
    assert!(prompt["result"]["messages"][0]["content"]["text"]
        .as_str()
        .unwrap()
        .contains("42"));
}

#[tokio::test]
async fn stdio_transport_speaks_newline_json_rpc() {
    let transport = StdioTransport::new(server());
    let input = concat!(
        "{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"initialize\",\"params\":{\"protocolVersion\":\"2025-03-26\",\"capabilities\":{},\"clientInfo\":{\"name\":\"t\",\"version\":\"1\"}}}\n",
        "{\"jsonrpc\":\"2.0\",\"method\":\"notifications/initialized\"}\n",
        "{\"jsonrpc\":\"2.0\",\"id\":2,\"method\":\"tools/list\",\"params\":{}}\n",
        "{\"jsonrpc\":\"2.0\",\"id\":3,\"method\":\"tools/call\",\"params\":{\"name\":\"search_orders\",\"arguments\":{\"query\":\"hats\"}}}\n",
    );
    let mut output: Vec<u8> = Vec::new();
    transport
        .serve(input.as_bytes(), &mut output)
        .await
        .unwrap();
    let lines: Vec<Value> = String::from_utf8(output)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert_eq!(lines.len(), 3, "notification gets no reply");
    assert_eq!(lines[0]["result"]["protocolVersion"], "2025-03-26");
    // Stdio principal holds every scope by default.
    assert_eq!(lines[1]["result"]["tools"].as_array().unwrap().len(), 2);
    assert_eq!(lines[2]["result"]["isError"], false);
}

fn http_server() -> Arc<McpServer> {
    let server = server();
    let tokens = BearerTokens::new();
    tokens.add(TOKEN, "http-agent", ["orders:read"]).unwrap();
    server.set_authenticator(Arc::new(tokens));
    server
}

fn post(body: Value, token: Option<&str>, session: Option<&str>) -> HttpRequest {
    HttpRequest {
        method: "POST".to_owned(),
        authorization: token.map(|token| format!("Bearer {token}")),
        session_id: session.map(str::to_owned),
        body: body.to_string().into_bytes(),
        ..HttpRequest::default()
    }
}

fn initialize_body() -> Value {
    json!({
        "jsonrpc": "2.0", "id": 1, "method": "initialize",
        "params": {"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "t", "version": "1"}}
    })
}

#[tokio::test]
async fn http_requires_auth_and_binds_sessions_to_the_principal() {
    let transport = HttpTransport::new(http_server());

    let anonymous = transport.handle(post(initialize_body(), None, None)).await;
    assert_eq!(anonymous.status, 401);
    assert!(anonymous
        .headers
        .iter()
        .any(|(name, _)| name == "www-authenticate"));

    let wrong = transport
        .handle(post(
            initialize_body(),
            Some("wrong-token-0123456789"),
            None,
        ))
        .await;
    assert_eq!(wrong.status, 401);

    let opened = transport
        .handle(post(initialize_body(), Some(TOKEN), None))
        .await;
    assert_eq!(opened.status, 200);
    let session = opened
        .headers
        .iter()
        .find(|(name, _)| name == "mcp-session-id")
        .map(|(_, value)| value.clone())
        .expect("session id header");
    assert!(session.len() >= 32);

    // No session header: refused.
    let no_session = transport
        .handle(post(
            json!({"jsonrpc": "2.0", "id": 2, "method": "tools/list", "params": {}}),
            Some(TOKEN),
            None,
        ))
        .await;
    assert_eq!(no_session.status, 400);

    let listed = transport
        .handle(post(
            json!({"jsonrpc": "2.0", "id": 2, "method": "tools/list", "params": {}}),
            Some(TOKEN),
            Some(&session),
        ))
        .await;
    assert_eq!(listed.status, 200);
    let body: Value = serde_json::from_str(&listed.body).unwrap();
    assert_eq!(body["result"]["tools"].as_array().unwrap().len(), 1);

    // DELETE ends the session; reuse answers 404.
    let deleted = transport
        .handle(HttpRequest {
            method: "DELETE".to_owned(),
            authorization: Some(format!("Bearer {TOKEN}")),
            session_id: Some(session.clone()),
            ..HttpRequest::default()
        })
        .await;
    assert_eq!(deleted.status, 204);
    let reused = transport
        .handle(post(
            json!({"jsonrpc": "2.0", "id": 3, "method": "ping", "params": {}}),
            Some(TOKEN),
            Some(&session),
        ))
        .await;
    assert_eq!(reused.status, 404);
}

#[tokio::test]
async fn http_without_authenticator_fails_closed() {
    let transport = HttpTransport::new(server());
    let response = transport
        .handle(post(initialize_body(), Some(TOKEN), None))
        .await;
    assert_eq!(response.status, 503);
}

#[tokio::test]
async fn http_stateless_mode_skips_sessions_but_not_auth() {
    let server = http_server();
    server.set_stateless_http(true);
    let transport = HttpTransport::new(server);
    let listed = transport
        .handle(post(
            json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list", "params": {}}),
            Some(TOKEN),
            None,
        ))
        .await;
    assert_eq!(listed.status, 200);
    let anonymous = transport
        .handle(post(
            json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list", "params": {}}),
            None,
            None,
        ))
        .await;
    assert_eq!(anonymous.status, 401);
}

// -- framework integration ------------------------------------------

fn create() -> Application {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_envs([("MCP_TOKEN", TOKEN), ("MCP_TOKEN_SCOPES", "orders:read")])
        .with_providers(|providers| {
            providers.add(McpServiceProvider);
        })
        .create()
}

#[laravel::test(app = create)]
async fn provider_registers_endpoint_and_server(app: Application) {
    let server = app.resolve::<McpServer>().await;
    server
        .tools()
        .add_typed(
            ToolDefinition::new("search_orders", "Search orders")
                .input_schema(InputSchema::object().required("query", Property::string()))
                .requires("orders:read"),
            |_context, args: SearchArgs| async move {
                Ok(ToolResult::text(format!("found {}", args.query)))
            },
        )
        .unwrap();

    // Unauthenticated: refused before any tool is reachable.
    app.post("/mcp")
        .body(initialize_body().to_string().into_bytes())
        .header("content-type", "application/json")
        .await
        .assert_status(401);

    let opened = app
        .post("/mcp")
        .body(initialize_body().to_string().into_bytes())
        .header("content-type", "application/json")
        .header("authorization", format!("Bearer {TOKEN}"))
        .await;
    opened.assert_ok();
    let session = opened
        .header("mcp-session-id")
        .expect("session header")
        .to_owned();

    let called = app
        .post("/mcp")
        .body(
            json!({
                "jsonrpc": "2.0", "id": 2, "method": "tools/call",
                "params": {"name": "search_orders", "arguments": {"query": "shoes"}}
            })
            .to_string()
            .into_bytes(),
        )
        .header("content-type", "application/json")
        .header("authorization", format!("Bearer {TOKEN}"))
        .header("mcp-session-id", session)
        .await;
    called.assert_ok();
    assert!(called.text().contains("found shoes"));
}

fn create_without_token() -> Application {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_providers(|providers| {
            providers.add(McpServiceProvider);
        })
        .create()
}

#[laravel::test(app = create_without_token)]
async fn provider_without_token_fails_closed(app: Application) {
    app.post("/mcp")
        .body(initialize_body().to_string().into_bytes())
        .header("content-type", "application/json")
        .header("authorization", format!("Bearer {TOKEN}"))
        .await
        .assert_status(503);
}
