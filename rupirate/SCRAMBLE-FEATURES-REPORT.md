# rupirate-scramble: features report

Upstream: dedoc/scramble for Laravel PHP (verified against scramble.dedoc.co,
"How it works", and the Scalar API reference docs, 2026-12-08). The Rust port
is judged against what Scramble PHP does: gather API routes, infer request
documentation from validation, infer responses from return types, document
implicit 422/403/abort responses, serve `/docs/api` and `/docs/api.json`.

## Built in this loop

- Live docs routes. The provider registers `GET /docs/api.json` and
  `GET /docs/api` (configurable paths, `SCRAMBLE_SERVE_DOCS=false` to switch
  them off). Both serve a snapshot taken with `Scramble::snapshot(&app)` in
  `main`; 503 until the first snapshot. The UI page embeds the document
  inline (Scalar `type="application/json"` script tag), so it needs no
  separate JSON file. Handlers are public in `src/handlers.rs` for custom
  paths.
- Query parameters from a struct. `Operation::query_params::<T>()` expands a
  `schemars` struct into one query parameter per field, with required flags
  and doc-comment descriptions. Nested types are inlined
  (`schema::inline_schema_refs`); recursive types terminate at the cycle.
- Header and cookie parameters (`Parameter::header`, `Parameter::cookie`).
- Optional request bodies (`request_body_optional::<T>()`).
- Error response helpers: `validation_error_response` (422, Laravel's
  `{"message", "errors"}` shape), `unauthorized_response` (401),
  `forbidden_response` (403), `not_found_response` (404). None overwrites
  an explicit response for the same status.
- Security from middleware. A route behind the framework's `Authenticate`
  middleware requires `bearerAuth` on its operation; the scheme is added to
  components whenever any operation requires it. Guest middleware such as
  `RedirectIfAuthenticated` does not match. Plus per-operation
  `requires_security_scheme(name)`.
- Domain routes. `RouteInfo.domain` documents per-operation servers
  (`https://{tenant}.example.com` with server variables). The same path and
  method on two domains keeps the first operation and merges the other
  domain's server onto it.
- Generator fixes proven live by tests: optional-expansion cap no longer
  emits an invalid literal `{id?}` path (falls back to the all-required
  form); a metadata override can no longer mark a path parameter optional;
  duplicate custom operation ids disambiguate (`show`, `show__2`).

## Already present before the loop (kept)

- OpenAPI 3.1 generation from the route table, path parameters, `ANY`
  expansion, configurable excludes, default operation ids.
- `Operation` metadata registry, `schemars` request/response schemas with
  `$defs` hoisting into `components.schemas`.
- `scramble:export` with `--output` and `--ui` (Scalar page by file URL).
- Global `bearerAuth` scheme via `SCRAMBLE_BEARER_AUTH`.

## Genuinely blocked (documented, not faked)

- Validation-rule inference. Scramble PHP turns `validate()` rules and
  FormRequest `rules()` into query parameters and request bodies. The
  framework's `Rule` type (`laravel-rust-http 0.2.0`,
  `src/validation/rules.rs`) is opaque: its kind and parameters are private
  with no public accessor. There is no supported way to read a rule back.
  The Rust-native equivalent is `schemars` types registered per handler.
- Return-type and API-resource inference. Scramble PHP follows controller
  return types and resource `toArray` methods. Rust has no runtime
  reflection over handlers, so responses come from `responds::<T>()`.
- Implicit 403/abort inference. Same reflection block as above; the 401/403/
  404/422 helpers are the manual equivalent.
- A per-request live document. The route table lives on `Application` and is
  not exposed to request handlers (`Container` exposes only `config()` and
  `resolve()`; request extensions carry only `CurrentRoute`). The provider
  can register routes but a handler cannot regenerate the document, so the
  live routes serve a snapshot. Verified against laravel-rust 0.2.0 and
  laravel-rust-core 0.2.0 source.
- Automatic route registration is not possible from a provider for the same
  reason above; the snapshot call in `main` is the one manual step.

## Deliberately not built

- `info.contact`, `info.license`, `externalDocs`: small additions, not in
  Scramble PHP's core surface; listed in Limitations.
- Non-JSON content types for request bodies and responses: out of scope for
  a first release; listed in Limitations.
- Tag descriptions: tags are names only.
- A YAML export format: no YAML dependency in the workspace; JSON is the
  documented format.

## Design decisions (mine, not the user's)

- Live docs routes are on by default (`SCRAMBLE_SERVE_DOCS=true`). An app
  route on the same method and path fails at startup with a `registered
  twice` error naming both handlers; the failure is loud by framework
  design, proven live.
- A snapshot is taken once and refreshed only by calling `snapshot` again.
  Staleness is the price of the framework's missing handler-side route
  access, and the 503 before the first snapshot makes a forgotten snapshot
  visible.
- Server-variable defaults are the parameter's own name (for example
  `tenant` for `{tenant}`).
- The 422 helper documents Laravel's exact `{"message", "errors"}` shape.
- No new dependencies were added.
