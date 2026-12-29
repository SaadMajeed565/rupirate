# Changelog

## 0.5.0 — 2026-12-27

- Moved to Laravel Rust 0.7 (skipping the 0.6 pin; includes 0.6 behavioral changes). Breaking for applications still on Laravel Rust 0.5: upgrade the framework first. Check default table-name inflection (0.6), login throttling (0.6), and `ASSET_URL` asset serving (0.7) where they apply.
- If `ASSET_URL` is set, Laravel Rust 0.7 now serves built Vite assets from it.

## 0.4.0 — 2026-12-23

- Security hardening from the ecosystem-wide wild-attacker audit (two waves, plus a reattack of the upgraded tree): stricter input validation and resource bounds, fail-closed error paths, and regression tests for the holes found in this package. Inputs that were previously accepted and could crash, hang, leak, or bypass a check are now refused, so treat this as a breaking release even where the API shape is unchanged.
- Moved to Laravel Rust 0.5.
- **Breaking:** live docs routes are off by default (`SCRAMBLE_SERVE_DOCS=false`). Set `SCRAMBLE_SERVE_DOCS=true` to serve them; the export command and `Scramble::document` keep working either way.

## 0.3.1 — 2026-12-19

Documentation refresh: README and guide rewritten in the rupirate house style with complete, verified examples; package description corrected where it overclaimed. No behaviour change.

## 0.3.0 — 2026-12-15

- Quality sweep. Fixed: `$defs` hoisting now collects definitions nested inside other definitions and rewrites `#/$defs/...` references inside hoisted schemas too (previously left broken); operation ids can no longer collide with an existing suffixed id; `TRACE` operations are documented instead of dropped.
- Security: configured server URLs with a non-http(s) scheme are dropped; a route domain that could reshape the server URL (`expected@evil.example`) is not turned into a server; live docs routes send `Cache-Control: no-store`, `nosniff`, and frame denial; docs paths are normalized and deduplicated; schema inlining is depth-capped; Scalar is pinned to the 1.x line; export writes atomically.
- New: `OpenApi::validate()` (duplicate/missing operation ids, undeclared path parameters, invalid parameter locations and response keys, bad server schemes), `PathItem::operations()`, `Scramble::register_operations` / `remove_operation`. Auth-middleware detection no longer matches unrelated `Authenticate*` types. Route URIs without a leading slash and `{id:\\d+}` constraints normalize.

## 0.2.1 — 2026-12-09

- Docs only: DOCUMENTATION.md and LICENSE links in README.md and DOCUMENTATION.md are now absolute GitHub URLs so they work from crates.io.

## 0.2.0 — 2026-12-09

- Move to laravel-rust 0.3: sqlx removed, unified database API (framework pin only).

## 0.1.3 — 2026-12-08

Docs only, no code changed. README.md and DOCUMENTATION.md examples now use
the facade import paths (`rupirate::scramble::`), with the import-path note
flipped and the facade recommendation line added. The direct install snippets
now say 0.1.3.

## 0.1.2 — 2026-12-08

Docs only, no code changed. DOCUMENTATION.md now shows the facade install instructions first (`cargo add rupirate --features scramble`), matching the README. The direct install snippets now say 0.1.2.

## 0.1.1 — 2026-12-08

Docs only, no code changed. README now shows the facade install
instructions (`cargo add rupirate --features scramble`). The direct install
snippets now say 0.1.1.

## 0.1.0 — 2026-12-08

- Initial release.
- OpenAPI 3.1 document generation from the application's route table
  (`Application::routes()`), with path parameters, optional-parameter
  expansion, `ANY` expansion, and configurable excludes.
- `Operation` metadata registry on the `Scramble` service, with
  `schemars`-derived request/response schemas hoisted into
  `components.schemas`.
- `scramble:export` command, with `--output` and `--ui` (Scalar docs page).
- `Scramble::document(&app)` / `document_from(&RouteTable)` helpers.
- Live docs routes `GET /docs/api.json` and `GET /docs/api` (Scalar UI
  with the document embedded), served from a snapshot taken with
  `Scramble::snapshot(&app)` in `main`; 503 until the first snapshot,
  `SCRAMBLE_SERVE_DOCS=false` to switch them off.
- Query parameters from a whole struct (`query_params::<T>()`), header
  and cookie parameters, optional request bodies, and 401/403/404/422
  response helpers.
- Bearer auth from config, per-operation security, or routes behind the
  framework's `Authenticate` middleware; domain-bound routes documented
  with per-operation servers.
- Known limitations: no inference of validation rules or handler return
  types (Rust has no runtime reflection over handlers, and the
  framework's `Rule` type exposes no public introspection); the live
  routes serve a snapshot, not a per-request document.
