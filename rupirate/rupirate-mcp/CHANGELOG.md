# Changelog

## 0.3.0 — 2026-12-27

- Moved to Laravel Rust 0.7 (skipping the 0.6 pin; includes 0.6 behavioral changes). Breaking for applications still on Laravel Rust 0.5: upgrade the framework first. Check default table-name inflection (0.6), login throttling (0.6), and `ASSET_URL` asset serving (0.7) where they apply.

## 0.2.0 — 2026-12-23

- Security hardening from the ecosystem-wide wild-attacker audit (two waves, plus a reattack of the upgraded tree): stricter input validation and resource bounds, fail-closed error paths, and regression tests for the holes found in this package. Inputs that were previously accepted and could crash, hang, leak, or bypass a check are now refused, so treat this as a breaking release even where the API shape is unchanged.
- Moved to Laravel Rust 0.5.

## 0.1.1 — 2026-12-19

Documentation refresh: README and guide rewritten in the rupirate house style with complete, verified examples; package description corrected where it overclaimed. No behaviour change.

All notable changes to `rupirate-mcp` will be documented in this file.

## 0.1.0 - 2026-12-15

- First release. Model Context Protocol server for Laravel Rust, the counterpart of `laravel/mcp`: tools, resources, and prompts as separate registries with typed tool arguments, over stdio (`mcp:serve`) and Streamable HTTP (`POST /mcp`) on the framework's routing, throttle, body limit, and console. Protocol revisions 2025-06-18, 2025-03-26, and 2024-11-05.
- Input schemas are advertised to clients and enforced on every call, with per-item scopes filtering lists and calls so forbidden items are indistinguishable from missing ones.
- Fail-closed HTTP authentication: bearer tokens or a custom authenticator, anonymous access only by explicit opt-in, sessions bound to their principal, origin checking, and a stateless mode.
- Hostile-caller bounds: message and result size caps, JSON depth and node caps, batch caps, rate and concurrency limits, handler timeouts with abort, and panic isolation. Internal errors never leak detail.
- `McpClient` in-memory test client and `mcp:list` command.
