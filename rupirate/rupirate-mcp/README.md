# rupirate-mcp

[![crates.io](https://img.shields.io/crates/v/rupirate-mcp.svg)](https://crates.io/crates/rupirate-mcp)
[![downloads](https://img.shields.io/crates/d/rupirate-mcp.svg)](https://crates.io/crates/rupirate-mcp)
[![license](https://img.shields.io/crates/l/rupirate-mcp.svg)](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-mcp/LICENSE)
[![docs.rs](https://docs.rs/rupirate-mcp/badge.svg)](https://docs.rs/rupirate-mcp)

Expose your application to AI agents as tools they can call, resources they can read, and prompts they can render, over stdio for local clients and Streamable HTTP for remote ones. It is built on the framework's routing, throttle, body limit, and console.

## Features

- Tools, resources (fixed and templated), and prompts as separate registries, one concept per type, with typed tool arguments.
- Input schemas that are advertised to clients and enforced on every call: types, required fields, bounds, enums, and no unexpected properties by default.
- Per-item scopes: a caller only sees and can call what its scopes allow, and forbidden items answer exactly like missing ones.
- Fail-closed HTTP authentication with bearer tokens or your own authenticator over your user or token store; anonymous HTTP only by explicit opt-in.
- Hostile-caller bounds everywhere: message and result size caps, JSON depth and node caps, batch caps, rate and concurrency limits, handler timeouts, and panic isolation.
- Sessions bound to the principal that opened them, origin checking against DNS rebinding, and a stateless mode for load-balanced deployments.
- An in-memory `McpClient` for protocol-level tests, plus `mcp:serve` and `mcp:list` commands.

## Installation

Recommended: install through the rupirate facade, one dependency with only the features you enable.

```toml
[dependencies]
rupirate = { version = "0.6.0", features = ["mcp"] }
```

```bash
# Or with cargo:
cargo add rupirate --features mcp
```

Or install the crate directly:

```toml
[dependencies]
rupirate-mcp = "0.2.0"
```

Examples use the facade paths (`rupirate::mcp::...`). If you installed the crate directly, use `rupirate_mcp::...` instead.

```toml
# Or install the crate directly:
[dependencies]
rupirate-mcp = "0.2.0"
```


Register the provider in your application:

```rust
use laravel::Application;
use rupirate::mcp::McpServiceProvider;

Application::configure().with_providers(|providers| {
    providers.add(McpServiceProvider);
});
```

The provider binds the configured `McpServer`, registers the HTTP endpoint, and adds the `mcp:serve` and `mcp:list` commands. It ships no migrations.

## Quick Start

This example is an orders application with a `search_orders` tool. Set a bearer token for HTTP callers, then register the tool on the injected server from your own provider's `boot`:

```text
MCP_TOKEN=<a long random token, at least 16 characters>
MCP_TOKEN_SCOPES=orders:read
```

```rust
use rupirate::mcp::{
    InputSchema, McpServer, Property, ToolAnnotations, ToolDefinition, ToolResult,
};

server.tools().add_typed(
    ToolDefinition::new("search_orders", "Search orders by text")
        .input_schema(InputSchema::object()
            .required("query", Property::string().max_length(200))
            .property("limit", Property::integer().minimum(1.0).maximum(50.0)))
        .requires("orders:read")
        .annotations(ToolAnnotations::read_only()),
    |context, args: SearchArgs| async move {
        Ok(ToolResult::json(search(&context.principal, &args).await?))
    },
)?;
```

Point an HTTP client at `POST /mcp` with `Authorization: Bearer <token>`, or a local client at `cargo run -- mcp:serve` for stdio. **Note:** with no token and no custom authenticator, the HTTP endpoint fails closed with 503; it never serves tools anonymously by default.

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

## Documentation

See [DOCUMENTATION.md](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-mcp/DOCUMENTATION.md) for the full guide: tools, resources, prompts, authentication and scopes, both transports, limits, and testing.

## Limitations

- No server-initiated SSE stream: `GET /mcp` answers 405, which the protocol permits, and clients use request-response. There are no list-changed notifications, resource subscriptions, sampling, or elicitation.
- Sessions are in memory on one process; use stateless mode behind a load balancer.
- Input schema enforcement covers the documented JSON Schema subset; other keywords advertise to clients but your handler must check them.
- Tool results are text and structured JSON; image and audio content blocks are not produced.

## License

MIT. See [LICENSE](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-mcp/LICENSE).
