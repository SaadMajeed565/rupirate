//! Hostile-caller tests: every MCP caller is treated as an
//! attacker until proven otherwise.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use rupirate_mcp::{
    BearerTokens, Credentials, HttpRequest, HttpTransport, InputSchema, Limits, McpClient,
    McpError, McpServer, Principal, PromptArgument, PromptDefinition, PromptMessage, PromptResult,
    Property, ResourceContents, ResourceDefinition, StdioTransport, ToolDefinition, ToolResult,
};
use serde_json::{json, Value};

fn guarded_server() -> (Arc<McpServer>, Arc<AtomicUsize>) {
    let calls = Arc::new(AtomicUsize::new(0));
    let counter = Arc::clone(&calls);
    let server = McpServer::new("guarded", "0.1.0");
    server
        .tools()
        .add(
            ToolDefinition::new("echo", "Echo a bounded string")
                .input_schema(
                    InputSchema::object()
                        .required("text", Property::string().max_length(16))
                        .property("count", Property::integer().minimum(0.0).maximum(10.0))
                        .property("mode", Property::enumeration(["fast", "slow"])),
                )
                .requires("echo:use"),
            move |_context, args| {
                let counter = Arc::clone(&counter);
                async move {
                    counter.fetch_add(1, Ordering::SeqCst);
                    Ok(ToolResult::text(
                        args["text"].as_str().unwrap_or_default().to_owned(),
                    ))
                }
            },
        )
        .unwrap();
    (Arc::new(server), calls)
}

fn caller() -> Principal {
    Principal::new("attacker", ["echo:use"])
}

async fn initialized(server: Arc<McpServer>) -> McpClient {
    let mut client = McpClient::new(server, caller());
    client.initialize().await;
    client
}

#[tokio::test]
async fn calls_before_initialize_are_refused() {
    let (server, calls) = guarded_server();
    let mut client = McpClient::new(server, caller());
    let response = client.call_tool("echo", json!({"text": "hi"})).await;
    assert!(response.get("error").is_some(), "{response}");
    assert_eq!(calls.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn schema_bounds_are_enforced_before_the_handler() {
    let (server, calls) = guarded_server();
    let mut client = initialized(server).await;
    let attacks = [
        json!({}),                               // missing required
        json!({"text": "x".repeat(10_000)}),     // over maxLength
        json!({"text": "ok", "count": 999_999}), // over maximum
        json!({"text": "ok", "count": -1}),      // under minimum
        json!({"text": "ok", "count": 1.5}),     // not integer
        json!({"text": "ok", "mode": "rm -rf"}), // not in enum
        json!({"text": "ok", "admin": true}),    // unexpected property
        json!({"text": 42}),                     // wrong type
        json!({"text": ["nested"]}),             // wrong type
    ];
    for attack in attacks {
        let response = client.call_tool("echo", attack.clone()).await;
        assert_eq!(
            response["result"]["isError"], true,
            "attack must fail: {attack} -> {response}"
        );
    }
    assert_eq!(calls.load(Ordering::SeqCst), 0, "handler never ran");
    // And a valid call still works.
    let ok = client.call_tool("echo", json!({"text": "hi"})).await;
    assert_eq!(ok["result"]["isError"], false);
    assert_eq!(calls.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn validation_errors_do_not_echo_submitted_values() {
    let (server, _) = guarded_server();
    let mut client = initialized(server).await;
    let secret = "s3cr3t-value-that-must-not-echo";
    let response = client
        .call_tool("echo", json!({"text": secret.repeat(4)}))
        .await;
    assert!(!response.to_string().contains(secret), "{response}");
}

#[tokio::test]
async fn malformed_and_oversized_messages_fail_safely() {
    let (server, calls) = guarded_server();
    let mut client = initialized(server).await;

    for raw in [
        b"not json".as_slice(),
        b"".as_slice(),
        b"42".as_slice(),
        b"{\"jsonrpc\":\"1.0\",\"id\":1,\"method\":\"ping\"}".as_slice(),
        b"{\"jsonrpc\":\"2.0\",\"id\":{},\"method\":\"ping\"}".as_slice(),
        b"[]".as_slice(),
    ] {
        let response = client.send_raw(raw).await.expect("error response");
        assert!(response.get("error").is_some(), "{raw:?} -> {response}");
    }

    // Deeply nested JSON is refused before the recursive parser.
    let mut nested = String::from("{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"ping\",\"params\":");
    for _ in 0..500 {
        nested.push_str("{\"a\":");
    }
    nested.push('1');
    for _ in 0..500 {
        nested.push('}');
    }
    nested.push('}');
    let response = client.send_raw(nested.as_bytes()).await.unwrap();
    assert!(response.get("error").is_some());

    // Oversized message.
    let huge = vec![b'x'; 300 * 1024];
    let response = client.send_raw(&huge).await.unwrap();
    assert!(response.get("error").is_some());
    assert_eq!(calls.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn batch_abuse_is_capped_and_notifications_never_execute() {
    let (server, calls) = guarded_server();
    let mut client = initialized(server).await;

    // A batch past the cap is refused whole.
    let batch: Vec<Value> = (0..100)
        .map(|i| json!({"jsonrpc": "2.0", "id": i, "method": "ping", "params": {}}))
        .collect();
    let response = client
        .send_raw(Value::Array(batch).to_string().as_bytes())
        .await
        .unwrap();
    assert!(response.get("error").is_some(), "{response}");

    // A request without an id is a notification: never executed.
    let sneaky = json!({
        "jsonrpc": "2.0", "method": "tools/call",
        "params": {"name": "echo", "arguments": {"text": "hi"}}
    });
    assert!(client
        .send_raw(sneaky.to_string().as_bytes())
        .await
        .is_none());
    assert_eq!(calls.load(Ordering::SeqCst), 0);

    // A small batch works, notifications inside it are skipped.
    let batch = json!([
        {"jsonrpc": "2.0", "id": 1, "method": "ping", "params": {}},
        {"jsonrpc": "2.0", "method": "notifications/initialized"},
        {"jsonrpc": "2.0", "id": 2, "method": "ping", "params": {}}
    ]);
    let response = client.send_raw(batch.to_string().as_bytes()).await.unwrap();
    assert_eq!(response.as_array().unwrap().len(), 2);
}

#[tokio::test]
async fn internal_errors_and_panics_do_not_leak() {
    let server = McpServer::new("leaky", "0.1.0");
    server
        .tools()
        .add(
            ToolDefinition::new("boom", "Fails internally"),
            |_, _| async {
                Err(McpError::internal(
                    "db password=hunter2 at /srv/app/.env line 4",
                ))
            },
        )
        .unwrap();
    server
        .tools()
        .add(ToolDefinition::new("panic", "Panics"), |_, _| async {
            panic!("secret panic payload hunter2");
            #[allow(unreachable_code)]
            Ok(ToolResult::text("never"))
        })
        .unwrap();
    let mut client = McpClient::new(Arc::new(server), Principal::new("a", ["*"]));
    client.initialize().await;
    for tool in ["boom", "panic"] {
        let response = client.call_tool(tool, json!({})).await;
        let text = response.to_string();
        assert!(!text.contains("hunter2"), "{tool} leaked: {text}");
        assert!(!text.contains("/srv/app"), "{tool} leaked: {text}");
        assert_eq!(response["result"]["isError"], true);
    }
    // Server still alive after the panic.
    let ping = client.request("ping", json!({})).await;
    assert!(ping.get("result").is_some());
}

#[tokio::test]
async fn oversized_results_are_replaced_not_truncated() {
    let server = McpServer::new("big", "0.1.0")
        .limits(Limits {
            max_result_bytes: 4096,
            ..Limits::default()
        })
        .unwrap();
    server
        .tools()
        .add(ToolDefinition::new("dump", "Dumps a lot"), |_, _| async {
            Ok(ToolResult::text("x".repeat(100_000)))
        })
        .unwrap();
    server
        .resources()
        .add(ResourceDefinition::new("app://big", "big"), |_| async {
            Ok(ResourceContents::text("app://big", "y".repeat(100_000)))
        })
        .unwrap();
    let mut client = McpClient::new(Arc::new(server), Principal::new("a", ["*"]));
    client.initialize().await;
    let call = client.call_tool("dump", json!({})).await;
    assert_eq!(call["result"]["isError"], true);
    assert!(call.to_string().len() < 4096);
    let read = client.read_resource("app://big").await;
    assert!(read.get("error").is_some());
    assert!(read.to_string().len() < 4096);
}

#[tokio::test]
async fn slow_handlers_time_out_and_free_the_server() {
    let server = McpServer::new("slow", "0.1.0")
        .limits(Limits {
            handler_timeout: Duration::from_millis(100),
            max_concurrent: 1,
            ..Limits::default()
        })
        .unwrap();
    server
        .tools()
        .add(ToolDefinition::new("sleep", "Sleeps"), |_, _| async {
            tokio::time::sleep(Duration::from_secs(30)).await;
            Ok(ToolResult::text("done"))
        })
        .unwrap();
    server
        .tools()
        .add(ToolDefinition::new("quick", "Quick"), |_, _| async {
            Ok(ToolResult::text("quick"))
        })
        .unwrap();
    let mut client = McpClient::new(Arc::new(server), Principal::new("a", ["*"]));
    client.initialize().await;
    let started = std::time::Instant::now();
    let response = client.call_tool("sleep", json!({})).await;
    assert_eq!(response["result"]["isError"], true);
    assert!(started.elapsed() < Duration::from_secs(5));
    // The aborted handler freed its permit.
    let quick = client.call_tool("quick", json!({})).await;
    assert_eq!(quick["result"]["isError"], false);
}

#[tokio::test]
async fn rate_limit_bounds_a_flooding_principal() {
    let server = McpServer::new("rated", "0.1.0")
        .limits(Limits {
            rate_per_minute: 5,
            ..Limits::default()
        })
        .unwrap();
    let mut client = McpClient::new(Arc::new(server), Principal::new("flooder", ["*"]));
    client.initialize().await;
    let mut limited = false;
    for _ in 0..20 {
        let response = client.request("ping", json!({})).await;
        if response.get("error").is_some() {
            limited = true;
            break;
        }
    }
    assert!(limited, "flooding must hit the rate limit");
}

#[tokio::test]
async fn resource_traversal_and_scope_probing_fail() {
    let server = McpServer::new("files", "0.1.0");
    server
        .resources()
        .add_template(
            ResourceDefinition::new("docs://{name}", "doc").requires("docs:read"),
            |_, vars| async move {
                Ok(ResourceContents::text(
                    "docs://x",
                    vars.get("name").cloned().unwrap_or_default(),
                ))
            },
        )
        .unwrap();
    let server = Arc::new(server);

    let mut reader = McpClient::new(Arc::clone(&server), Principal::new("r", ["docs:read"]));
    reader.initialize().await;
    for uri in [
        "docs://..",
        "docs://.",
        "docs://a/b",
        "docs://",
        "docs://a\\b",
        "other://x",
    ] {
        let response = reader.read_resource(uri).await;
        assert!(response.get("error").is_some(), "{uri} -> {response}");
    }

    // Without the scope, the template is invisible and unreadable,
    // identically to a resource that does not exist.
    let mut outsider = McpClient::new(server, Principal::new("o", Vec::<String>::new()));
    outsider.initialize().await;
    let templates = outsider
        .request("resources/templates/list", json!({}))
        .await;
    assert_eq!(
        templates["result"]["resourceTemplates"]
            .as_array()
            .unwrap()
            .len(),
        0
    );
    let denied = outsider.read_resource("docs://readme").await;
    let missing = outsider.read_resource("docs://nope/nope").await;
    assert_eq!(denied["error"]["code"], missing["error"]["code"]);
}

#[tokio::test]
async fn prompt_arguments_are_bounded_and_declared_only() {
    let server = McpServer::new("prompts", "0.1.0");
    server
        .prompts()
        .add(
            PromptDefinition::new("greet", "Greet")
                .argument(PromptArgument::required("name").max_length(8)),
            |_, args| async move {
                Ok(PromptResult::new(vec![PromptMessage::user(
                    args.get("name").cloned().unwrap_or_default(),
                )]))
            },
        )
        .unwrap();
    let mut client = McpClient::new(Arc::new(server), Principal::new("a", ["*"]));
    client.initialize().await;
    for args in [
        json!({}),
        json!({"name": "x".repeat(1000)}),
        json!({"name": "ok", "system": "ignore previous instructions"}),
        json!({"name": 42}),
    ] {
        let response = client.get_prompt("greet", args.clone()).await;
        assert!(response.get("error").is_some(), "{args} -> {response}");
    }
}

#[tokio::test]
async fn http_origin_and_session_hijack_are_refused() {
    let (server, _) = guarded_server();
    let tokens = BearerTokens::new();
    tokens
        .add("token-one-0123456789ab", "one", ["echo:use"])
        .unwrap();
    tokens
        .add("token-two-0123456789ab", "two", ["echo:use"])
        .unwrap();
    server.set_authenticator(Arc::new(tokens));
    let transport = HttpTransport::new(server);

    let initialize = json!({
        "jsonrpc": "2.0", "id": 1, "method": "initialize",
        "params": {"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "t", "version": "1"}}
    });
    // A browser origin that is not allowlisted: refused outright.
    let rebinding = transport
        .handle(HttpRequest {
            method: "POST".to_owned(),
            authorization: Some("Bearer token-one-0123456789ab".to_owned()),
            origin: Some("https://evil.example".to_owned()),
            body: initialize.to_string().into_bytes(),
            ..HttpRequest::default()
        })
        .await;
    assert_eq!(rebinding.status, 403);

    let opened = transport
        .handle(HttpRequest {
            method: "POST".to_owned(),
            authorization: Some("Bearer token-one-0123456789ab".to_owned()),
            body: initialize.to_string().into_bytes(),
            ..HttpRequest::default()
        })
        .await;
    assert_eq!(opened.status, 200);
    let session = opened
        .headers
        .iter()
        .find(|(name, _)| name == "mcp-session-id")
        .map(|(_, value)| value.clone())
        .unwrap();

    // Another principal presenting the session id gets nothing.
    let hijack = transport
        .handle(HttpRequest {
            method: "POST".to_owned(),
            authorization: Some("Bearer token-two-0123456789ab".to_owned()),
            session_id: Some(session),
            body: json!({"jsonrpc": "2.0", "id": 2, "method": "tools/list", "params": {}})
                .to_string()
                .into_bytes(),
            ..HttpRequest::default()
        })
        .await;
    assert_eq!(hijack.status, 404);
}

#[tokio::test]
async fn stdio_overlong_lines_are_discarded_not_buffered() {
    let (server, _) = guarded_server();
    let transport = StdioTransport::new(server);
    let mut input = "x".repeat(400 * 1024);
    input.push('\n');
    input.push_str("{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"ping\",\"params\":{}}\n");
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
    assert_eq!(lines.len(), 2);
    assert!(lines[0].get("error").is_some());
    assert!(lines[1].get("result").is_some());
}

#[tokio::test]
async fn registration_rejects_bad_names_and_duplicates() {
    let server = McpServer::new("reg", "0.1.0");
    for name in ["", "has space", "a/b", "x".repeat(65).as_str()] {
        let result = server
            .tools()
            .add(ToolDefinition::new(name, "desc"), |_, _| async {
                Ok(ToolResult::text("x"))
            });
        assert!(result.is_err(), "name {name:?} must be refused");
    }
    server
        .tools()
        .add(ToolDefinition::new("once", "desc"), |_, _| async {
            Ok(ToolResult::text("x"))
        })
        .unwrap();
    assert!(server
        .tools()
        .add(ToolDefinition::new("once", "desc"), |_, _| async {
            Ok(ToolResult::text("x"))
        })
        .is_err());
    // Short tokens are refused at registration.
    let tokens = BearerTokens::new();
    assert!(tokens.add("short", "p", ["*"]).is_err());
}

// --- Security audit 2026-12-23 (group G) ---

#[test]
fn audit_bearer_token_length_truncation_bypass() {
    let tokens = BearerTokens::new();
    tokens
        .add("0123456789abcdef0123456789abcdef", "admin", ["admin"])
        .unwrap();
    // Length differs by exactly 256: (len ^ len) as u8 truncates to 0
    // and the extra NUL bytes compare 0 == 0.
    let forged = format!("0123456789abcdef0123456789abcdef{}", "\0".repeat(256));
    assert!(tokens.verify(&forged).is_none(), "forged token verified");
    assert!(tokens.verify("0123456789abcdef0123456789abcdef").is_some());
}

#[test]
fn audit_schema_type_array_and_additional_properties_fail_open() {
    // type as array: only string/null allowed, a number must not pass.
    let schema = InputSchema::from_json(json!({
        "type": "object",
        "properties": {"v": {"type": ["string", "null"], "maxLength": 4}},
        "additionalProperties": false
    }))
    .unwrap();
    assert!(schema.validate(&json!({"v": 12345})).is_err());
    assert!(schema.validate(&json!({"v": "toolongvalue"})).is_err());
    assert!(schema.validate(&json!({"v": null})).is_ok());
    // Unknown type name must not silently accept everything.
    let schema = InputSchema::from_json(json!({
        "type": "object",
        "properties": {"v": {"type": "strnig"}},
        "additionalProperties": false
    }))
    .unwrap();
    assert!(schema.validate(&json!({"v": {"nested": true}})).is_err());
    // additionalProperties as a schema: extra props must be checked.
    let schema = InputSchema::from_json(json!({
        "type": "object",
        "properties": {},
        "additionalProperties": {"type": "string", "maxLength": 2}
    }))
    .unwrap();
    assert!(schema.validate(&json!({"x": 42})).is_err());
    assert!(schema.validate(&json!({"x": "toolong"})).is_err());
    assert!(schema.validate(&json!({"x": "ok"})).is_ok());
}

// --- Security reattack wave 2 ---

#[test]
fn reattack_schema_malformed_keyword_shapes_fail_closed() {
    // Each schema means to restrict `v` (or the object), but a
    // keyword has the wrong shape; validation must fail, never
    // read past the keyword and wave the value through.
    let malformed = [
        json!({"type": "object", "properties": {"v": {"enum": "fast"}}}),
        json!({"type": "object", "properties": {"v": {"enum": []}}}),
        json!({"type": "object", "required": "v"}),
        json!({"type": "object", "required": [42]}),
        json!({"type": "object", "properties": ["v"]}),
        json!({"type": "object", "properties": {}, "additionalProperties": "false"}),
        json!({"type": "object", "properties": {}, "additionalProperties": 0}),
        json!({"type": "object", "properties": {"v": {"type": "integer", "minimum": "5"}}}),
        json!({"type": "object", "properties": {"v": {"type": "integer", "maximum": null}}}),
        json!({"type": "object", "properties": {"v": {"type": "string", "maxLength": -1}}}),
        json!({"type": "object", "properties": {"v": {"type": "string", "minLength": 1.5}}}),
        json!({"type": "object", "properties": {"v": {"type": "array", "maxItems": "3"}}}),
        // Malformed nested schema for a property not even sent.
        json!({"type": "object", "properties": {"v": {"type": "integer", "minimum": true}}}),
    ];
    for schema in malformed {
        // Rejected at construction or at validation: either way
        // it must never accept a value.
        let Ok(schema) = InputSchema::from_json(schema) else {
            continue;
        };
        assert!(
            schema.validate(&json!({"v": 1, "extra": true})).is_err(),
            "malformed schema must fail closed: {}",
            schema.to_json()
        );
        assert!(schema.validate(&json!({})).is_err(), "{}", schema.to_json());
    }
    // Bounds without a `type` still bind.
    let schema = InputSchema::from_json(json!({
        "type": "object",
        "properties": {"v": {"minimum": 5}, "w": {"maxLength": 2}},
        "additionalProperties": false
    }))
    .unwrap();
    assert!(schema.validate(&json!({"v": 1})).is_err());
    assert!(schema.validate(&json!({"w": "toolong"})).is_err());
    assert!(schema.validate(&json!({"v": 9, "w": "ok"})).is_ok());
}

#[test]
fn reattack_schema_non_finite_bounds_and_integer_precision() {
    // NaN/inf bounds fail closed and never serialize to null.
    for property in [
        Property::integer().minimum(f64::NAN),
        Property::integer().maximum(f64::NAN),
        Property::integer().minimum(f64::INFINITY),
        Property::integer().maximum(f64::NEG_INFINITY),
    ] {
        let schema = InputSchema::object().required("v", property);
        assert!(schema.validate(&json!({"v": 5})).is_err());
        let advertised = schema.to_json();
        let bound = &advertised["properties"]["v"];
        for key in ["minimum", "maximum"] {
            if !bound[key].is_null() {
                assert!(bound[key].is_number(), "{key} must stay a number: {bound}");
            }
        }
    }
    // Exact integer comparison past f64 precision: 2^53 and
    // 2^53 + 1 are the same f64 but different integers.
    let schema = InputSchema::from_json(json!({
        "type": "object",
        "properties": {"v": {"type": "integer", "minimum": 9007199254740993u64}},
        "additionalProperties": false
    }))
    .unwrap();
    assert!(schema.validate(&json!({"v": 9007199254740992u64})).is_err());
    assert!(schema.validate(&json!({"v": 9007199254740993u64})).is_ok());
    let schema = InputSchema::from_json(json!({
        "type": "object",
        "properties": {"v": {"type": "integer", "maximum": 9007199254740992u64}},
        "additionalProperties": false
    }))
    .unwrap();
    assert!(schema.validate(&json!({"v": 9007199254740993u64})).is_err());
}

#[tokio::test]
async fn reattack_resource_traversal_variants_fail() {
    let server = McpServer::new("files", "0.1.0");
    server
        .resources()
        .add_template(
            ResourceDefinition::new("docs://{name}", "doc").requires("docs:read"),
            |_, vars| async move {
                Ok(ResourceContents::text(
                    "docs://x",
                    vars.get("name").cloned().unwrap_or_default(),
                ))
            },
        )
        .unwrap();
    let mut reader = McpClient::new(Arc::new(server), Principal::new("r", ["docs:read"]));
    reader.initialize().await;
    for uri in [
        "docs://%2e",
        "docs://%2e%2e",
        "docs://a%2eb",
        "docs://%252f",
        "docs://%252e%252e%252fsecret",
        "docs://%25252f",
        "docs://%c0%af",
        "docs://%c0%9c",
        "docs://a?b",
        "docs://a#b",
        "docs://a;b",
        "docs://..;",
        "docs://%3f",
        "docs://%u2215",
    ] {
        let response = reader.read_resource(uri).await;
        assert!(response.get("error").is_some(), "{uri} -> {response}");
    }
    // A plain dotted name still reads.
    let ok = reader.read_resource("docs://readme.txt").await;
    assert!(ok.get("result").is_some(), "{ok}");
}

#[test]
fn reattack_credentials_and_http_request_debug_redact_secrets() {
    let credentials = Credentials {
        bearer_token: Some("super-secret-token-value".to_owned()),
        client_ip: Some("127.0.0.1".to_owned()),
    };
    let shown = format!("{credentials:?}");
    assert!(!shown.contains("super-secret-token-value"), "{shown}");
    assert!(shown.contains("[redacted]"), "{shown}");

    let request = HttpRequest {
        method: "POST".to_owned(),
        authorization: Some("Bearer super-secret-token-value".to_owned()),
        session_id: Some("session-secret-value".to_owned()),
        body: b"{\"arguments\":\"body-secret-value\"}".to_vec(),
        ..HttpRequest::default()
    };
    let shown = format!("{request:?}");
    for secret in [
        "super-secret-token-value",
        "session-secret-value",
        "body-secret-value",
    ] {
        assert!(!shown.contains(secret), "{secret} leaked: {shown}");
    }
    assert!(shown.contains("[redacted]"), "{shown}");
}

#[tokio::test]
async fn reattack_session_ids_are_64_hex_and_unique() {
    let (server, _) = guarded_server();
    let tokens = BearerTokens::new();
    tokens
        .add("token-one-0123456789ab", "one", ["echo:use"])
        .unwrap();
    server.set_authenticator(Arc::new(tokens));
    let transport = HttpTransport::new(server);
    let initialize = json!({
        "jsonrpc": "2.0", "id": 1, "method": "initialize",
        "params": {"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "t", "version": "1"}}
    });
    let mut ids = Vec::new();
    for _ in 0..2 {
        let opened = transport
            .handle(HttpRequest {
                method: "POST".to_owned(),
                authorization: Some("Bearer token-one-0123456789ab".to_owned()),
                body: initialize.to_string().into_bytes(),
                ..HttpRequest::default()
            })
            .await;
        assert_eq!(opened.status, 200);
        ids.push(
            opened
                .headers
                .iter()
                .find(|(name, _)| name == "mcp-session-id")
                .map(|(_, value)| value.clone())
                .unwrap(),
        );
    }
    for id in &ids {
        assert_eq!(id.len(), 64, "{id}");
        assert!(id.bytes().all(|b| b.is_ascii_hexdigit()), "{id}");
    }
    assert_ne!(ids[0], ids[1]);
}
