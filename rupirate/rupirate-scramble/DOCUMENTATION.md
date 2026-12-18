# rupirate-scramble documentation

- [Introduction](#introduction)
- [Installation](#installation)
- [Getting Started](#getting-started)
- [Generating the document](#generating-the-document)
  - [What every route gets](#what-every-route-gets)
  - [Optional path parameters](#optional-path-parameters)
  - [Duplicate operation ids](#duplicate-operation-ids)
- [Operation metadata](#operation-metadata)
- [Request and response schemas](#request-and-response-schemas)
  - [Request bodies](#request-bodies)
  - [Responses](#responses)
- [Query parameters](#query-parameters)
  - [One parameter at a time](#one-parameter-at-a-time)
  - [A whole struct at once](#a-whole-struct-at-once)
- [Error responses](#error-responses)
- [Security](#security)
  - [Bearer auth for every operation](#bearer-auth-for-every-operation)
  - [Bearer auth for one operation](#bearer-auth-for-one-operation)
  - [Auth middleware](#auth-middleware)
- [Domains and servers](#domains-and-servers)
- [Live docs routes](#live-docs-routes)
  - [Taking the snapshot](#taking-the-snapshot)
  - [Before the first snapshot](#before-the-first-snapshot)
  - [Custom paths](#custom-paths)
- [Exporting the document](#exporting-the-document)
- [Excluding routes](#excluding-routes)
- [Configuration](#configuration)
- [Limitations](#limitations)
- [License](#license)

## Introduction

Scramble turns the routes your application already registers into an OpenAPI 3.1 document. You do not write a spec file. You register routes as usual, add metadata for the handlers you want to describe, and Scramble generates the document from the two together.

The package has five moving parts.

- Routes. The framework's route table is the source of paths, methods, path parameters, domains, and middleware.
- Operations. The metadata you register per handler: summary, description, tags, parameters, request body, responses, and security.
- Schemas. JSON Schema values from your `schemars` types, used for request bodies, responses, and query parameters.
- Snapshot. A document built once in `main`, which the live docs routes serve.
- Export. A command that writes the document to a file, with an optional Scalar docs page.

The running example in this guide is a small users API. It has three routes and two types.

```rust
use serde::Serialize;

#[derive(Serialize, schemars::JsonSchema)]
struct CreateUser {
    name: String,
    email: String,
}

#[derive(Serialize, schemars::JsonSchema)]
struct User {
    id: i64,
    name: String,
    email: String,
}
```

```rust
routing.api(|route| {
    route.get("/users", list_users);
    route.get("/users/{id}", show_user);
    route.post("/users", store_user);
});
```

## Installation

```toml
# Recommended - quick setup through the rupirate facade (one dependency, enable only what you need):
rupirate = { version = "0.4", features = ["scramble"] }
```

```bash
# Or with cargo:
cargo add rupirate --features scramble
```

Examples use the facade paths (`rupirate::scramble::`). If you installed the crate directly, use `rupirate_scramble::` instead.

```toml
# Or install the crate directly:
[dependencies]
rupirate-scramble = "0.3.0"
```

Or from a local checkout of <https://github.com/SaadMajeed565/rupirate>:

```toml
[dependencies]
rupirate-scramble = { path = "../rupirate-scramble" }
```

Register the provider in `src/app.rs` (see `src/provider.rs`).

```rust
Application::configure().with_providers(|providers| {
    providers.add(rupirate::scramble::ScrambleServiceProvider);
})
```

The provider registers the `Scramble` service, the `scramble:export` command, and the live docs routes. It needs no migration and no database.

## Getting Started
The examples below use the rupirate facade, the recommended way to use this package.

Register metadata for one handler, then export the document.

```rust
use rupirate::scramble::{Operation, Scramble};

app.resolve::<Scramble>().await.operation(
    "app::http::handlers::users::store",
    Operation::new()
        .summary("Create a user")
        .tag("users")
        .request_body::<CreateUser>()
        .responds::<User>(201, "Created"),
);
```

The handler path is the one `route:list` shows for the route. Register metadata in a `booted` callback or anywhere you hold the app, before you export or snapshot.

```bash
laravel scramble:export
```

The command writes `openapi.json` in the working directory. Open it and you see `/api/users` with a `GET` and a `POST`, `/api/users/{id}` with a `GET`, and the `CreateUser` and `User` schemas under `components.schemas`.

## Generating the document

`src/generator.rs` builds the document from routes and registered operations. You call it through `Scramble::document(&app)` or `Scramble::document_from(&route_table)`.

```rust
let document = app.resolve::<Scramble>().await.document(&app);
let json = document.to_json().unwrap();
```

`document.to_json()` serializes the document as pretty JSON, the same text `scramble:export` writes. Routes without registered metadata still appear in the document.

### What every route gets

Every documented route gets its path parameters and a default `operationId`, even when you register nothing for it. The `GET /api/users/{id}` route gets a required `id` path parameter of type string and the operation id `get_api_users_id`.

`HEAD` methods never appear: every `GET` route already answers `HEAD`, and documenting it adds noise. A `route:any` route expands to `get`, `post`, `put`, `patch`, `delete`, and `options`.

### Optional path parameters

A route with an optional segment documents one path per combination. `/api/users/{id?}` becomes `/api/users` and `/api/users/{id}`. The path without the segment has no `id` parameter, and the path with it has a required one.

Optional segments multiply paths, so expansion stops at 64 combinations. Past that cap the route documents once, with every optional segment required. That form is always valid OpenAPI, where a literal `{id?}` would not be.

### Duplicate operation ids

Every operation id in the document is unique. A custom id you register twice becomes `show` and `show__2`. Two routes that expand from one optional segment also get distinct ids when they would otherwise collide.

## Operation metadata

`src/document.rs` defines `Operation`, the builder you register per handler. Every method returns the operation, so you chain them.

```rust
use rupirate::scramble::Operation;

Operation::new()
    .summary("Create a user")
    .description("Creates a user and returns it with its new id.")
    .tag("users")
    .deprecated()
```

`summary` is a one-line label, `description` is longer text, and `tag` groups the operation in the docs UI. Call `tag` once per tag. `deprecated` marks the operation deprecated.

`operation_id` sets a custom id. Leave it unset and the generator builds one from the method and URI. A route always contributes its path parameters and a default id; everything else comes from what you register here.

## Request and response schemas

`src/schema.rs` turns your types into JSON Schema with `schemars`. OpenAPI 3.1 is JSON Schema, so a derived schema slots straight into the document. Nested types land in `components.schemas` and are referenced with `$ref`.

### Request bodies

`request_body::<T>()` describes the body as JSON from a `schemars` type, and marks it required.

```rust
Operation::new()
    .summary("Create a user")
    .request_body::<CreateUser>()
```

The store operation in the running example documents a required `application/json` body with the `CreateUser` schema. Use `request_body_optional::<T>()` when the client may send no body at all.

### Responses

`response(status, description)` documents a response with no body. `responds::<T>(status, description)` documents one whose JSON body follows a `schemars` type.

```rust
Operation::new()
    .summary("Show a user")
    .responds::<User>(200, "The user")
    .response(404, "No user with that id")
```

An operation with no responses at all gets a default `200` response with the description `OK`. A response you register replaces that default for its status only.

## Query parameters

### One parameter at a time

`Parameter::query::<T>(name)` adds one query parameter whose schema comes from a `schemars` type. It is optional unless you mark it required.

```rust
use rupirate::scramble::document::Parameter;

Operation::new()
    .summary("List users")
    .parameter(Parameter::query::<u32>("page").required())
    .parameter(Parameter::query::<String>("search"))
```

`Parameter::query::<u32>("page")` documents `page` as an integer query parameter. `.required()` marks it required, and `.description("...")` adds a description.

`Parameter::header(name)` and `Parameter::cookie(name)` add string parameters in those locations. Both are optional unless you mark them required.

### A whole struct at once

`query_params::<T>()` expands a struct into one query parameter per field. Each field becomes a query parameter, required when the struct lists it as required, with the field's description and schema.

```rust
use schemars::JsonSchema;

#[derive(JsonSchema)]
struct ListUsers {
    /// The page number.
    page: u32,
    search: Option<String>,
}

Operation::new()
    .summary("List users")
    .query_params::<ListUsers>()
```

The list operation documents `page` as a required integer with the description `The page number.`, and `search` as an optional string. Doc comments on fields become descriptions. A type that is not a struct with properties adds nothing.

Nested types inside a query struct are inlined into the parameter schemas. A recursive type inlines to an empty schema at the point of the cycle, instead of recursing forever.

## Error responses

`src/document.rs` also has helpers for the responses Laravel sends on its own. Each one only adds its status when the operation does not already document it, so an explicit response always wins.

```rust
Operation::new()
    .summary("Create a user")
    .request_body::<CreateUser>()
    .responds::<User>(201, "Created")
    .validation_error_response()
    .unauthorized_response()
    .forbidden_response()
    .not_found_response()
```

| Helper | Status | Body |
|---|---|---|
| `validation_error_response` | 422 | `{"message": ..., "errors": {"field": ["..."]}}` |
| `unauthorized_response` | 401 | None |
| `forbidden_response` | 403 | None |
| `not_found_response` | 404 | None |

The 422 shape matches the JSON Laravel sends when request validation fails. Use `validation_error_response` on operations that validate input, and `not_found_response` on operations that look a resource up by id.

## Security

### Bearer auth for every operation

Set `SCRAMBLE_BEARER_AUTH=true` (see `src/config.rs`) and the document gains a `bearerAuth` HTTP scheme with bearer format `JWT`, plus a global security requirement on every operation.

```bash
SCRAMBLE_BEARER_AUTH=true
```

Operations that declare their own security keep it: operation security overrides the global requirement in OpenAPI.

### Bearer auth for one operation

`requires_bearer_auth()` requires the `bearerAuth` scheme on one operation. The scheme is added to `components.securitySchemes` when any operation requires it, even when the global flag is off.

```rust
Operation::new()
    .summary("List users")
    .requires_bearer_auth()
```

`requires_security_scheme(name)` requires any other scheme by name. The scheme itself must exist in the document's components: only `bearerAuth` is added automatically.

### Auth middleware

A route behind the framework's `Authenticate` middleware requires `bearerAuth` on its operation, with no metadata needed. The generator reads the middleware type names from the route table and matches the `Authenticate` type (including generic forms such as `AuthenticateVia<G>`). A guest middleware such as `RedirectIfAuthenticated` does not match.

## Domains and servers

`src/generator.rs` documents domain-bound routes with per-operation servers. A route bound to `{tenant}.example.com` gets this server on its operation.

```json
"servers": [
  {
    "url": "https://{tenant}.example.com",
    "variables": {
      "tenant": { "default": "tenant" }
    }
  }
]
```

The URL uses `https` and keeps every `{parameter}` as a server variable, with the parameter's own name as the default. Registered metadata that already sets `servers` wins over the route's domain.

The same path and method on two domains is legal in the framework, but OpenAPI has one operation slot per path and method. The generator keeps the first operation and records the other domain's server on it, so no domain is silently lost.

## Live docs routes

`src/handlers.rs` serves the live documentation. The provider registers `GET /docs/api.json` and `GET /docs/api` (or the configured paths) when `serve_docs` is on, which it is by default.

### Taking the snapshot

The live routes serve a snapshot, not a document generated per request. Laravel Rust exposes the route table on `Application` but not to request handlers, so the application takes the snapshot once, in `main`, after `Application::create()` (see `src/service.rs`).

```rust
let app = Application::configure().with_providers(|providers| {
    providers.add(rupirate::scramble::ScrambleServiceProvider);
}).create();
app.resolve::<Scramble>().await.snapshot(&app);
app.run()
```

Register operation metadata before you snapshot: metadata registered after a snapshot does not appear until you snapshot again. Call `snapshot` again any time to refresh the served document. `has_snapshot()` tells you whether a snapshot exists, and `snapshot_document()` returns a copy of it.

`GET /docs/api.json` serves the snapshotted document as JSON. `GET /docs/api` serves a Scalar page with the document embedded in it, so the page needs no separate JSON file.

### Before the first snapshot

Both live routes answer 503 until the first snapshot, with a message telling you to call `snapshot` in `main`. A forgotten snapshot fails loudly instead of serving an empty document.

### Custom paths

Register the handlers on your own paths instead of the provider's defaults. The handlers are public in `src/handlers.rs`.

```rust
routing.routes(|route| {
    route.get("/api/openapi.json", rupirate::scramble::handlers::api_json);
    route.get("/api/docs", rupirate::scramble::handlers::api_docs);
});
```

Set `SCRAMBLE_SERVE_DOCS=false` when you register the handlers yourself, so the provider does not also register its defaults. An app route on the same method and path as a docs route fails at startup with a `registered twice` error, so the collision is loud instead of silent.

## Exporting the document

`src/commands.rs` implements `scramble:export`. It writes the document to `--output`, or to the configured `SCRAMBLE_OUTPUT` (`openapi.json` by default), creating parent directories as needed.

```bash
laravel scramble:export
laravel scramble:export --output docs/api.json
laravel scramble:export --ui
```

With `--ui` the command also writes a `docs.html` next to the JSON (see `src/ui.rs`). The page loads Scalar from a CDN and points it at the exported JSON file, so serve the two files together. The exported page references the JSON by file name, so it works from disk or from a static file server.

Build the document in code when you need it outside the command, for tests or a custom exporter.

```rust
let document = app.resolve::<Scramble>().await.document(&app);
let json = document.to_json().unwrap();
```

## Excluding routes

`src/config.rs` sets `exclude_paths`, a comma-separated list of URI patterns. A pattern ending in `/*` excludes everything under that prefix, and any other pattern excludes one exact URI. The default is `/docs,/docs/*,/up`, which keeps the health route and the docs routes themselves out of the document.

```bash
SCRAMBLE_EXCLUDE_PATHS=/docs,/docs/*,/up,/internal,/internal/*
```

Trailing slashes do not matter: `/up` excludes `/up/` as well. A prefix pattern does not swallow a longer name: `/docs` leaves `/docsx` alone.

## Validating the document

`OpenApi::validate()` returns every problem OpenAPI consumers commonly reject: duplicate or missing operation ids, path parameters missing from the path or undeclared, invalid parameter locations, response keys that are not status codes, operations with no responses, and server URLs with a non-http(s) scheme. An empty list means the document passes those checks; it is not a full OpenAPI validator.

```rust
let problems = document.validate();
assert!(problems.is_empty(), "{problems:?}");
```

## Configuration

`src/config.rs` defines `ScrambleConfig`. Set values in the environment or in `src/config/` like any other section.

| Field | Env | Default |
|---|---|---|
| `title` | `SCRAMBLE_TITLE` | `API Documentation` |
| `version` | `SCRAMBLE_VERSION` | `1.0.0` |
| `description` | `SCRAMBLE_DESCRIPTION` | _(empty)_ |
| `servers` | `SCRAMBLE_SERVERS` | _(empty)_: comma-separated URLs for the document's `servers` block |
| `output_path` | `SCRAMBLE_OUTPUT` | `openapi.json` |
| `exclude_paths` | `SCRAMBLE_EXCLUDE_PATHS` | `/docs,/docs/*,/up` |
| `bearer_auth` | `SCRAMBLE_BEARER_AUTH` | `false`: adds a `bearerAuth` scheme and a global requirement |
| `ui_title` | `SCRAMBLE_UI_TITLE` | `API Documentation` |
| `serve_docs` | `SCRAMBLE_SERVE_DOCS` | `true`: register the live docs routes |
| `docs_json_path` | `SCRAMBLE_DOCS_JSON_PATH` | `/docs/api.json` |
| `docs_ui_path` | `SCRAMBLE_DOCS_UI_PATH` | `/docs/api` |

Set `docs_json_path` or `docs_ui_path` to empty to skip that one route while keeping the other. Set `serve_docs` to `false` to register no docs routes at all.

## Limitations

- No inference of validation rules or handler return types. Rust has no runtime reflection over handlers, and the framework's `Rule` type exposes no public introspection in laravel-rust 0.4.0 (re-verified 2026-12-17: `Rule` fields are still private with no introspection getters), so schemas come from the `schemars` types you register per handler.
- No inference of return types, API resources, or `abort` calls. Scramble for PHP reads those from code; this port documents what you register and defaults the rest to a `200` response.
- The live routes serve a snapshot taken in `main`. Routes or metadata registered after the snapshot do not appear until you snapshot again.
- The Scalar docs pages load Scalar from a CDN, so they need network access to render.
- Tags are names only: tag descriptions are not supported.
- The document has no `info.contact`, `info.license`, or `externalDocs` block.
- Content types other than `application/json` are not supported for request bodies and responses.
- Database proofs are SQLite only: Postgres is not available on the machine this crate was built on. The crate itself uses no database.

> [!WARNING]
> The live docs routes document your API to anyone who can reach them. Put them behind authentication, or set `SCRAMBLE_SERVE_DOCS=false` and serve the exported file only where your audience can see it.

## License

MIT. See `LICENSE`.
