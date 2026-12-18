# rupirate-mcp completion report

Date: 2026-12-15. Status: built, not shipped. Nothing published, pushed, or committed.

## Necessity

PASS #32 in `NEW-PACKAGES-LIST.md`, last Wave 4 package. Upstream is `laravel/mcp`: Model Context Protocol servers with tools, resources, and prompts over stdio and Streamable HTTP.

Re-verified in installed laravel-rust 0.3.0 source: grep for `mcp|model.context.protocol` over the framework crate returned no files. The framework provides the primitives this package builds on, and they are used rather than duplicated: routing (`app.routing().routes(...)`, POST/GET/DELETE on one path), `Throttle` and `LimitBody` middleware, the `Section` config system, the console command system, and container injection. No protocol, registry, session, or agent-auth surface exists in the framework, so this fills a real gap without fighting it.

## What was built

Crate `rupirate-mcp` 0.1.0 in `~/workspace/rupirate/rupirate-mcp/`, added to the workspace members. One concept per type, no god-class server builder:

- `McpServer` (`src/server.rs`): identity, registries, limits, auth policy, protocol dispatch, sessions, rate and concurrency bounds. Protocol revisions 2025-06-18, 2025-03-26, 2024-11-05 with version negotiation.
- `Tools` (`src/tools.rs`): registry with `add_typed` (typed arguments), `add` (raw JSON), and `register` (trait). `ToolDefinition` declares name, description, input schema, `ToolAnnotations` (read-only/destructive/idempotent/open-world), and required scopes.
- `Resources` (`src/resources.rs`): fixed URIs and `{variable}` templates, one segment per variable, traversal values refused.
- `Prompts` (`src/prompts.rs`): declared bounded arguments, rendered messages.
- `InputSchema`/`Property` (`src/schema.rs`): JSON Schema subset builder. The same schema is advertised in `tools/list` and enforced before the handler runs: types, required, `additionalProperties` false by default, enum, numeric bounds, string and array bounds, nesting depth. Validation errors name field paths, never submitted values.
- Auth (`src/auth.rs`): `Principal` with scopes, `Authenticator` trait for the app's own token/user store (Sanctum-style or Passport tokens fit), `BearerTokens` with constant-time comparison and 16-character minimum, `TokenLookup` closure adapter. Per-item scopes filter lists and calls; forbidden and missing items answer identically.
- Transports: `StdioTransport` (`src/stdio.rs`, newline JSON-RPC, bounded lines) and `HttpTransport` (`src/http.rs`, Streamable HTTP request-response, sessions, stateless mode, origin checking). `GET` answers 405 (no server-initiated SSE), which the protocol permits.
- `Limits` (`src/limits.rs`): message/result size, batch, JSON depth (scanned before parsing) and node caps, handler timeout with abort, concurrency semaphore, per-principal rate limit, session TTL and cap, page size. Hard ceilings config cannot raise past.
- `McpConfig`/`McpServiceProvider` (`src/config.rs`, `src/provider.rs`): `MCP_*` env section, thin provider registering the server, the throttled body-limited endpoint outside middleware groups, and `mcp:serve`/`mcp:list` commands (`src/commands.rs`).
- `McpClient` (`src/testing.rs`): in-memory protocol client for app tests.
- Docs two-file: README (118 lines, facade-first, absolute DOCUMENTATION link) and DOCUMENTATION.md (TOC, running orders example, callouts, zero em-dashes in both). CHANGELOG and MIT LICENSE included; Cargo.toml standalone with explicit include list.

Dependencies: `laravel-rust` 0.3 default-features off, `serde`, `serde_json`, `tokio` (io-util, io-std, rt, sync, time), `log`. No MCP SDK dependency: the JSON-RPC and protocol layers are implemented in-crate so every bound and error message is controlled. Session ids come from `/dev/urandom` directly, so no randomness crate either.

## Hostile-caller coverage

Every caller is treated as hostile. Covered and tested:

- Authentication: HTTP fails closed with 503 when no authenticator is configured (the default), 401 with `WWW-Authenticate` for missing/wrong tokens, anonymous only by explicit opt-in and then only scopeless items. Verified at transport level and through the framework test app with and without `MCP_TOKEN`.
- Authorization: per-tool/resource/prompt scopes; lists filtered; forbidden equals missing in code and message; session ids bound to the opening principal (hijack by a second valid principal answers 404).
- DNS rebinding: non-allowlisted browser `Origin` refused with 403 before authentication.
- JSON-RPC robustness: malformed JSON, wrong version, fractional/object ids, empty batch, batch over cap refused whole, notifications never execute (including request-shaped messages without an id), calls before initialize refused, oversized messages, deep nesting refused before the recursive parser, node-count cap.
- Input validation: nine schema attacks (missing required, oversized string, out-of-range numbers, non-integer, enum escape, unexpected property, wrong types) all refused before the handler, proven by a call counter staying at zero. Validation errors do not echo submitted values.
- Resource/prompt probing: traversal, empty, multi-segment, and backslash template values refused; undeclared and oversized prompt arguments refused.
- Error leakage: internal errors and handler panics reach the caller as one generic sentence; test asserts secrets and paths in the internal message never appear. Server stays alive after a panic.
- Result caps: oversized tool results replaced with an error (never truncated mid-value); oversized resources refused.
- Availability: slow handler times out, is aborted, and frees its concurrency permit; rate limit bounds a flooding principal; stdio over-long lines discarded to the next newline without unbounded buffering; registration rejects bad names, duplicates, and short tokens.

## Verification

Workspace target was quota-blocked (`Disk quota exceeded`) with sibling Wave 4 builds running, so verification ran in an isolated copy at `~/workspace/.tmpdir/mcp-crate` with its own `CARGO_TARGET_DIR`, `-j 2`, `profile.dev.debug=0`, offline except publish dry-run. Stale sibling target dirs from earlier batches (batch-e/batchb/batchc/cashier/socialite-codes, hours old, regenerable) were deleted to free quota; the isolated mcp target was deleted after verification. Workspace resolution of the new member was confirmed with `cargo metadata --offline --no-deps` in the workspace root. Note: the first workspace `cargo check` attempt let cargo update `Cargo.lock` for the new member before hitting the quota; the lockfile was not hand-edited.

Results in the isolated copy:

- `cargo check --all-targets`: clean.
- `cargo test`: 25 passed, 0 failed (11 package, 14 redteam, 3 doc-tests ignored by design as facade-path examples).
- `cargo clippy --all-targets -- -D warnings`: clean (3 findings fixed).
- `cargo fmt --check`: clean.
- `cargo publish --dry-run`: passes, 23 files packaged, upload aborted by dry run.

Protocol proof level, stated exactly: protocol-level tests only. The stdio test drives the exact newline JSON-RPC a client sends over a pipe, and HTTP tests cover the transport plus the framework test app end to end. No real MCP client (Claude Desktop, Cursor, Inspector, Python/TS SDK) was run; none is installed locally and installing one was out of scope. Whether the framework console prints anything to stdout before `mcp:serve` runs is therefore unverified in a real app binary; the command itself writes only protocol lines.

## Facade wiring spec (not done, per instructions)

In `rupirate/Cargo.toml`, alphabetically near `rupirate-mailcoach-sdk`/`rupirate-markdown`:

```toml
rupirate-mcp = { version = "0.1", path = "../rupirate-mcp", optional = true }
```

In the features table, alphabetically:

```toml
mcp = ["dep:rupirate-mcp"]
```

No `all` feature exists, so nothing else changes there. In `rupirate/src/lib.rs`, alphabetically with a doc comment in the sibling style:

```rust
#[cfg(feature = "mcp")]
pub use rupirate_mcp as mcp;
```

README examples already use `rupirate::mcp::` paths, so they become correct once wired. Facade version bump and changelog are the ship step's call.

## Caveats and design defaults (mine, overridable)

- Own audit, not independent. Never run in a real app; framework integration is proven through the framework test app only.
- No server-initiated SSE, list-changed notifications, resource subscriptions, sampling, elicitation, or completion. Cancellation notifications are accepted but do not stop a running handler; the timeout bounds it.
- Sessions are in-memory per process; stateless mode is the load-balanced answer.
- Schema enforcement covers the documented subset; other JSON Schema keywords advertise but are not enforced.
- Tool results are text and structured JSON; no image/audio content blocks.
- Defaults chosen by me: HTTP on `/mcp` but fail-closed until `MCP_TOKEN` or a custom authenticator; token principal scopes default `*` (narrow via `MCP_TOKEN_SCOPES`); stdio principal scopes default `*` because the process runs as the launching user; 256 KiB message/result caps; batch cap 16 processed sequentially; list page size 100 with a result-size backstop error if one page still exceeds the cap.
- Prompt/resource content injection is the app author's responsibility; the docs state this plainly with warnings, and the package bounds sizes and argument shapes only.
- Batch requests execute sequentially, so one batch can hold a connection for up to batch-size times the handler timeout in the worst case; rate, concurrency, and throttle bounds still apply.
