# rupirate-mcp

- [Introduction](#introduction)
- [Installation](#installation)
- [Getting Started](#getting-started)
- [Tools](#tools)
  - [Typed arguments](#typed-arguments)
  - [Input schemas](#input-schemas)
  - [Annotations and scopes](#annotations-and-scopes)
  - [Results and errors](#results-and-errors)
- [Resources](#resources)
- [Prompts](#prompts)
- [Authentication and Authorization](#authentication-and-authorization)
  - [Bearer tokens](#bearer-tokens)
  - [Your own authenticator](#your-own-authenticator)
  - [Anonymous HTTP](#anonymous-http)
- [Transports](#transports)
  - [Stdio](#stdio)
  - [Streamable HTTP](#streamable-http)
  - [Sessions and stateless mode](#sessions-and-stateless-mode)
- [Limits](#limits)
- [Testing](#testing)
- [Configuration](#configuration)
- [API Reference](#api-reference)
  - [McpServer and the registries](#mcpserver-and-the-registries)
  - [Definitions, schemas, and results](#definitions-schemas-and-results)
  - [Authentication, transports, and testing](#authentication-transports-and-testing)
- [Limitations](#limitations)
- [License](#license)

## Introduction

`rupirate-mcp` gives your Laravel Rust application a Model Context Protocol server, so AI agents can use your application through one standard protocol instead of a custom integration per client. It is built on the framework's routing, throttle, body limit, and console rather than beside them.

You expose three kinds of item, each with its own registry type. Tools are functions the model can call, resources are read-only context it can fetch by URI, and prompts are parameterized message templates a user can pick. Every item declares the scopes a caller must hold, so each agent sees only what it may use.

The running example in this guide is an orders application with a `search_orders` tool, an `orders://{id}` resource, and a `summarize_order` prompt.

**Warning:** Treat every MCP caller as hostile. An agent, or anything that can reach your endpoint, can send malformed, oversized, or rapid-fire messages and can ask tools to do expensive work. This package bounds all of that, but your handlers still decide what a call may touch: check ownership against the principal, never against an identifier the arguments claim.

## Installation

Recommended: install through the rupirate facade, one dependency with only the features you enable.

```toml
[dependencies]
rupirate = { version = "0.7.0", features = ["mcp"] }
```

```bash
# Or with cargo:
cargo add rupirate --features mcp
```

Or install the crate directly:

```toml
[dependencies]
rupirate-mcp = "0.3.0"
```

Examples use the facade paths (`rupirate::mcp::...`). If you installed the crate directly, use `rupirate_mcp::...` instead.

```toml
# Or install the crate directly:
[dependencies]
rupirate-mcp = "0.3.0"
```


Register the provider in your application:

```rust
use laravel::Application;
use rupirate::mcp::McpServiceProvider;

Application::configure().with_providers(|providers| {
    providers.add(McpServiceProvider);
});
```

The provider discovers the `MCP_*` configuration, binds the configured `McpServer` in the container, registers the HTTP endpoint, and adds the `mcp:serve` and `mcp:list` commands.

## Getting Started

Set a bearer token for HTTP callers. Generate a long random value, at least 16 characters, and keep it out of source control:

```text
MCP_TOKEN=<a long random token>
MCP_TOKEN_SCOPES=orders:read
MCP_SERVER_NAME=orders-app
```

Register your items on the injected `McpServer` from your own provider's `boot`. Registration is interior-mutable, so items added at boot are served immediately:

```rust
use std::sync::Arc;

use laravel::container::Container;
use laravel::foundation::ServiceProvider;
use rupirate::mcp::{
    InputSchema, McpServer, Property, ToolAnnotations, ToolDefinition, ToolResult,
};

pub struct AgentServiceProvider;

impl ServiceProvider for AgentServiceProvider {
    async fn boot(&self, app: &Container) -> laravel::Result<()> {
        let server = app.resolve::<McpServer>().await.expect("mcp server");
        register(&server).expect("valid mcp registration");
        Ok(())
    }
}

fn register(server: &Arc<McpServer>) -> Result<(), rupirate::mcp::McpError> {
    server.tools().add_typed(
        ToolDefinition::new("search_orders", "Search orders by text")
            .input_schema(InputSchema::object()
                .required("query", Property::string().max_length(200))
                .property("limit", Property::integer().minimum(1.0).maximum(50.0)))
            .requires("orders:read")
            .annotations(ToolAnnotations::read_only()),
        |context, args: SearchArgs| async move {
            Ok(ToolResult::json(search_orders(&context.principal, &args).await?))
        },
    )
}
```

Point an HTTP client at `POST /mcp` with the `Authorization: Bearer <token>` header, or a local desktop or editor client at `cargo run -- mcp:serve`. Run `cargo run -- mcp:list` to see what you registered.

**Note:** With no `MCP_TOKEN` and no custom authenticator, the HTTP endpoint fails closed with 503. It never serves tools anonymously by default. Stdio still works, because that caller is the local user who launched the process.

## Tools

Tools live in `src/tools.rs`. You register them on `server.tools()`, and each registration declares a name, a description the model reads, an input schema, annotations, and required scopes.

### Typed arguments

Use `add_typed` so your handler receives a struct, and declare the schema explicitly beside it. The schema is what the model reads and what the server enforces; the struct is what your code reads:

```rust
#[derive(serde::Deserialize)]
struct SearchArgs {
    query: String,
    limit: Option<u32>,
}
```

A mismatch between schema and struct fails the call with a generic argument error, never a panic. Use `add` instead when your handler wants the raw JSON arguments, already validated against the schema.

Your handler receives a `ToolContext` with the verified `principal` and the `transport` (`"stdio"` or `"http"`). Scope every query by the principal: if the arguments name a customer, prove the principal may act for that customer before returning anything.

### Input schemas

`InputSchema` and `Property` in `src/schema.rs` build the JSON Schema subset MCP tools use. The same schema is advertised in `tools/list` and validated server-side before your handler runs:

```rust
InputSchema::object()
    .required("query", Property::string().max_length(200))
    .property("status", Property::enumeration(["paid", "shipped", "refunded"]))
    .property("tags", Property::array(Property::string()).max_items(10))
```

Supported keywords are `type`, `properties`, `required`, `additionalProperties`, `items`, `enum`, `minimum`, `maximum`, `minLength`, `maxLength`, `minItems`, `maxItems`, and `description`. Strings default to at most 4096 characters and arrays to at most 256 items. Unexpected properties are refused unless you call `allow_additional_properties(true)`, because an unexpected property is usually a caller probing for a field your handler might read.

You may also wrap a hand-written schema with `InputSchema::from_json`. Keywords outside the supported subset still advertise to clients, but only the subset is enforced, so your handler must check the rest. Validation errors name the field path, never the submitted value, so a caller cannot make the server echo a secret back.

### Annotations and scopes

Annotations tell clients how much to trust a call, so they can warn the user before a destructive one:

```rust
ToolAnnotations::read_only()
ToolAnnotations::destructive()
```

Mark anything that deletes or overwrites as destructive, anything side-effect free as read-only, and set `idempotent` and `open_world` on the struct when they apply. Annotations are advisory for the client; they do not replace scopes.

Call `.requires("orders:read")` once per required scope. A caller without every required scope does not see the tool in `tools/list`, and calling it answers exactly like calling a tool that does not exist, so tool names never leak across callers. A tool with no required scopes is visible to every authenticated caller, so give anything that reads private data or changes state a scope.

### Results and errors

Return `ToolResult::text` for plain text, `ToolResult::json` for structured output sent as `structuredContent` plus a JSON text block, and `ToolResult::error` for a failure the agent should see and can react to:

```rust
Ok(ToolResult::error("No order matches that id for your account."))
```

For failures, return `McpError::public` with a message you wrote, or `McpError::internal` for anything whose detail must stay server-side. Internal errors, database errors, and handler panics all reach the caller as one generic sentence; the detail is logged. Build public messages from your own words, never by interpolating SQL errors, file paths, or upstream responses.

A result larger than the configured cap is replaced with an error asking the caller to narrow the request. It is never truncated mid-value, so an agent never acts on half a record.

## Resources

Resources live in `src/resources.rs`. Register a fixed URI with `add`, or a template with `{variable}` segments with `add_template`:

```rust
server.resources().add_template(
    ResourceDefinition::new("orders://{id}", "order")
        .description("One order by id")
        .mime_type("application/json")
        .requires("orders:read"),
    |context, vars| async move {
        let id = vars.get("id").cloned().unwrap_or_default();
        let order = find_order_for(&context.principal, &id).await
            .ok_or_else(|| McpError::not_found("resource"))?;
        Ok(ResourceContents::json(format!("orders://{id}"), order))
    },
)?;
```

A template variable matches one URI segment and never matches an empty segment, a slash, a backslash, or a traversal value. Treat variables as hostile input anyway: check ownership against the principal, and never splice a variable into a file path or query unchecked. A resource the caller may not read answers exactly like one that does not exist.

**Warning:** Resource contents become model context. If a resource contains untrusted text, such as a customer message or a web page, the model may read instructions inside it as its own. Return untrusted text clearly delimited and labelled as data, and never let a resource instruct the model to call a destructive tool.

## Prompts

Prompts live in `src/prompts.rs`. Declare the arguments, with bounds, and render messages:

```rust
server.prompts().add(
    PromptDefinition::new("summarize_order", "Summarize one order")
        .argument(PromptArgument::required("order_id").max_length(64))
        .requires("orders:read"),
    |_context, args| async move {
        let id = args.get("order_id").cloned().unwrap_or_default();
        Ok(PromptResult::new(vec![PromptMessage::user(
            format!("Summarize order {id}, including its status and total."),
        )]))
    },
)?;
```

Only declared arguments are accepted, required ones must be present, and values are bounded strings. Because rendered prompt text is read as instruction, build it from your own words and clearly delimited argument values. Never splice untrusted stored content into a prompt as if it were yours.

## Authentication and Authorization

Authentication is who is calling; authorization is what their scopes allow. An `Authenticator` in `src/auth.rs` turns transport credentials into a `Principal`, and each tool, resource, and prompt declares the scopes it requires. The scope `*` grants everything, including items you register later, so grant it only to a caller you trust with all of them.

### Bearer tokens

`MCP_TOKEN` wires one bearer token to a principal holding `MCP_TOKEN_SCOPES`. For several machine callers, register each token with its own principal and scopes:

```rust
let tokens = BearerTokens::new();
tokens.add(token_a, "reporting-agent", ["orders:read"])?;
tokens.add(token_b, "support-agent", ["orders:read", "orders:write"])?;
server.set_authenticator(Arc::new(tokens));
```

Tokens must be at least 16 characters and are compared in constant time. Generate them with a password manager or `openssl rand -hex 32`; never reuse a session cookie or a password. A missing or wrong token answers 401 with a `WWW-Authenticate: Bearer` header and no hint about which part failed.

### Your own authenticator

Implement `Authenticator` over your own user or token store to give each caller its own principal: Laravel Rust framework personal access tokens, Passport OAuth tokens, or an API key table all fit. `TokenLookup` covers the common case of a closure from bearer token to principal:

```rust
server.set_authenticator(Arc::new(TokenLookup::new(|token| async move {
    let user = find_user_by_token(&token).await;
    Ok(user.map(|user| Principal::new(user.id, user.scopes)))
})));
```

Return `Ok(None)` for missing or invalid credentials. An authenticator error answers 503, never a silent anonymous pass.

### Anonymous HTTP

Anonymous HTTP is off by default. Setting `MCP_ALLOW_UNAUTHENTICATED_HTTP=true`, or `server.set_allow_unauthenticated_http(true)`, lets unauthenticated callers reach only items that require no scope. Turn it on only for a deliberately public, read-only server.

## Transports

### Stdio

`cargo run -- mcp:serve` serves newline-delimited JSON-RPC over stdin and stdout, which is how desktop and editor clients launch a local server. Configure the client to run that command in your application directory.

Stdout is the protocol channel, so nothing else in your application may print there while serving; log to stderr or a file. The caller is the local user who launched the process, so the stdio principal holds `MCP_STDIO_SCOPES`, every scope by default. Narrow it when the same binary serves less trusted local clients. Over-long lines are answered with an error and discarded to the next newline, never buffered without bound.

### Streamable HTTP

The provider registers `POST`, `GET`, and `DELETE` on `MCP_PATH` (`/mcp` by default), outside any middleware group, so no CSRF token or session cookie is involved. The framework throttle limits requests per client network (IPv4 address, IPv6 /64) and the body limit refuses oversized bodies while they are read.

A request carrying a browser `Origin` header that is not in `MCP_ALLOWED_ORIGINS` is refused with 403 before authentication. That is the DNS-rebinding defence the MCP specification requires of HTTP servers; non-browser clients send no Origin and are unaffected. Serve the endpoint over HTTPS in production, behind your usual TLS termination, because bearer tokens cross it.

`GET` answers 405: server-initiated SSE streams are not offered, which the specification permits, and clients fall back to request-response.

### Sessions and stateless mode

In session mode, `initialize` returns an `Mcp-Session-Id` header. Later requests must present it, it is bound to the principal that opened it, and it expires after the configured idle time. `DELETE` with the session header ends the session. A session id presented by a different principal is simply unknown.

Set `MCP_STATELESS=true` behind a load balancer: no session ids, no handshake state, each POST independent. Authentication, scopes, and limits still apply to every request.

## Limits

`Limits` in `src/limits.rs` bounds everything a caller can make the server do. The environment sets the common ones; construct `Limits` directly when you build a server yourself. Configuration may lower a limit but never raise it past a hard ceiling, so a stray env value cannot remove a bound.

| Limit | Default | What it bounds |
|---|---|---|
| `max_message_bytes` | 262144 | One JSON-RPC message, batch included |
| `max_result_bytes` | 262144 | One serialized result |
| `max_batch` | 16 | Requests in one batch array |
| `max_json_depth` | 64 | JSON nesting, checked before parsing |
| `max_json_nodes` | 10000 | JSON values in one message |
| `handler_timeout` | 30s | One handler run; on timeout the handler is aborted |
| `max_concurrent` | 32 | Handlers running at once across all callers |
| `rate_per_minute` | 300 | Requests per principal per minute |
| `session_ttl` | 30m | HTTP session idle lifetime |
| `max_sessions` | 1024 | Live HTTP sessions |
| `page_size` | 100 | Items in one list page |

Handlers run in their own task, so a panicking handler fails its own call and never the server. List endpoints paginate with an opaque cursor when a registry outgrows one page.

## Testing

`McpClient` in `src/testing.rs` speaks the protocol to a server in memory, with a principal you choose. It uses the same dispatch as the transports, bounds included, so a test proves what each caller can see and call:

```rust
let mut client = McpClient::new(server, Principal::new("agent", ["orders:read"]));
client.initialize().await;
let list = client.list_tools().await;
assert_eq!(list["result"]["tools"].as_array().unwrap().len(), 1);
let call = client.call_tool("search_orders", json!({"query": "shoes"})).await;
assert_eq!(call["result"]["isError"], false);
```

Test with a principal that lacks a scope as well as one that holds it. The refusal paths are where leaks live.

## Configuration

| Env | Default | Meaning |
|---|---|---|
| `MCP_SERVER_NAME` | `rupirate-mcp` | Server name shown to clients |
| `MCP_SERVER_VERSION` | `0.1.0` | Server version shown to clients |
| `MCP_INSTRUCTIONS` | _(empty)_ | Guidance shown to the model; every caller reads it |
| `MCP_PATH` | `/mcp` | Path the HTTP endpoint is registered on |
| `MCP_HTTP_ENABLED` | `true` | Register the HTTP endpoint; stdio is always available |
| `MCP_TOKEN` | _(empty)_ | Bearer token for HTTP callers, at least 16 characters |
| `MCP_TOKEN_SCOPES` | `*` | Comma-separated scopes the token principal holds |
| `MCP_ALLOW_UNAUTHENTICATED_HTTP` | `false` | Allow anonymous HTTP callers, who see only scopeless items |
| `MCP_ALLOWED_ORIGINS` | _(empty)_ | Comma-separated browser origins allowed to call the endpoint |
| `MCP_STATELESS` | `false` | Serve HTTP without sessions |
| `MCP_STDIO_SCOPES` | `*` | Comma-separated scopes for the local stdio caller |
| `MCP_MAX_MESSAGE_BYTES` | `262144` | Largest single message, in bytes |
| `MCP_MAX_RESULT_BYTES` | `262144` | Largest serialized result, in bytes |
| `MCP_MAX_BATCH` | `16` | Most requests in one batch |
| `MCP_HANDLER_TIMEOUT_SECONDS` | `30` | How long one handler may run |
| `MCP_MAX_CONCURRENT` | `32` | Most handlers running at once |
| `MCP_RATE_PER_MINUTE` | `300` | Most requests per principal per minute; `0` disables |
| `MCP_SESSION_TTL_SECONDS` | `1800` | HTTP session idle lifetime |
| `MCP_HTTP_THROTTLE_PER_MINUTE` | `120` | HTTP requests per minute per client network (IPv4 address, IPv6 /64) |

Invalid configuration, such as a short token, a malformed path, or an out-of-range limit, fails startup with a clear message instead of serving something unintended.

## API Reference

### McpServer and the registries

| Method | What it does |
|---|---|
| `McpServer::new(name, version)` | Build a server yourself. `instructions(..)` and `limits(..)` refine it. |
| `tools()` / `resources()` / `prompts()` | The three registries. |
| `Tools::add(definition, handler)` / `add_typed(definition, handler)` / `register(tool)` | Register a tool with raw JSON arguments, typed arguments, or a `Tool` implementation. |
| `Resources::add(definition, handler)` / `add_template(definition, handler)` | Register a fixed URI or a `{variable}` template. |
| `Prompts::add(definition, handler)` | Register a prompt. |
| `set_authenticator(..)` / `set_allow_unauthenticated_http(..)` / `set_allowed_origins(..)` / `set_stateless_http(..)` / `set_stdio_scopes(..)` | Wire authentication and transport policy on a server you built. |
| `handle_message(..)` | Dispatch one protocol message, as the transports do. |

### Definitions, schemas, and results

| Type | What it is |
|---|---|
| `ToolDefinition` / `ResourceDefinition` / `PromptDefinition` | Declare an item: name or URI, description, and required scopes with `requires(scope)`. |
| `InputSchema` / `Property` | The advertised and enforced argument schema. |
| `ToolAnnotations` | `read_only()` and `destructive()` hints for clients. |
| `ToolContext` | What a handler receives: the verified `principal` and the `transport`. |
| `ToolResult` / `Content` | `text`, `json`, and `error` results. |
| `ResourceContents` / `PromptResult` / `PromptMessage` / `PromptArgument` | Resource and prompt results and arguments. |

### Authentication, transports, and testing

| Type | What it is |
|---|---|
| `Principal` | Who is calling: an id and its scopes. `allows(required)` checks them. |
| `Authenticator` / `BearerTokens` / `TokenLookup` / `Credentials` | Turn transport credentials into a principal. |
| `StdioTransport` / `HttpTransport` | The two transports: `serve_stdio()` and `handle(request)`. |
| `Limits` | Every bound a caller is held to, with `validate()`. |
| `McpClient` | The in-memory test client: `initialize`, `list_tools`, `call_tool`, `read_resource`, `get_prompt`. |
| `McpConfig` / `McpError` | The `MCP_*` section, with `server()` building the configured server, and the error type. |

## Limitations

- No server-initiated SSE stream: `GET /mcp` answers 405, which the protocol permits, and clients use request-response. There are no list-changed notifications, resource subscriptions, sampling, or elicitation.
- Sessions are in memory on one process; use stateless mode behind a load balancer.
- Input schema enforcement covers the documented JSON Schema subset; other keywords advertise to clients but your handler must check them.
- Tool results are text and structured JSON; image and audio content blocks are not produced.
- Cancellation notifications are accepted but do not stop a running handler; the handler timeout bounds it instead.

## License

MIT. See [LICENSE](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-mcp/LICENSE).
