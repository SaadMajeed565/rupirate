# rupirate-scramble

- [Introduction](#introduction)
- [Installation](#installation)
- [Getting Started](#getting-started)
- [Generating the document](#generating-the-document)
  - [What every route gets](#what-every-route-gets)
  - [Optional path parameters](#optional-path-parameters)
  - [Domain-bound routes](#domain-bound-routes)
  - [Duplicate operation ids](#duplicate-operation-ids)
  - [Excluding routes](#excluding-routes)
- [Operation metadata](#operation-metadata)
- [Request and response schemas](#request-and-response-schemas)
  - [Request bodies](#request-bodies)
  - [Responses](#responses)
- [Query parameters](#query-parameters)
  - [One parameter at a time](#one-parameter-at-a-time)
  - [A whole struct at once](#a-whole-struct-at-once)
  - [Header and cookie parameters](#header-and-cookie-parameters)
- [Error responses](#error-responses)
- [Security](#security)
  - [Bearer auth for every operation](#bearer-auth-for-every-operation)
  - [Security from your routes](#security-from-your-routes)
  - [Security per operation](#security-per-operation)
- [Tags](#tags)
- [Exporting the document](#exporting-the-document)
- [Serving the document live](#serving-the-document-live)
  - [Custom docs paths](#custom-docs-paths)
  - [Turning the live routes off](#turning-the-live-routes-off)
- [Building the document in code](#building-the-document-in-code)
- [Validating the document](#validating-the-document)
- [Configuration](#configuration)
- [API Reference](#api-reference)
  - [Scramble](#scramble)
  - [Operation](#operation)
  - [Parameter](#parameter)
  - [OpenApi](#openapi)
- [Limitations](#limitations)
- [License](#license)

## Introduction

An API document drifts from the API the moment it is written by hand. Scramble removes the handwriting: it reads the routes your Laravel Rust application registers and turns them into an OpenAPI 3.1 document, so the document lists exactly the routes the application serves. Every route appears automatically, with its path parameters, a default `operationId`, and a default `200` response. The parts a route table cannot know, what an operation does, what it accepts, and what it returns, you register as `Operation` metadata for the handler, with schemas taken from your own `schemars`-derived types.

The running example is a shop API with three user routes:

```text
GET  /api/users
GET  /api/users/{id}
POST /api/users
```

With no metadata at all, the document already describes all three paths. Registering metadata for the create handler adds its summary, request body, and `201` response. From there you export the document to `openapi.json` for API consumers and client generators, serve it live at `/docs/api.json` with a Scalar page at `/docs/api`, or build it in code and do something else with it.

## Installation

Recommended, through the rupirate facade (one dependency, enable only what you need):

```toml
[dependencies]
rupirate = { version = "0.6.0", features = ["scramble"] }
```

Or with cargo:

```bash
cargo add rupirate --features scramble
```

Or install the crate directly:

```toml
[dependencies]
rupirate-scramble = "0.4.0"
```

```bash
cargo add rupirate-scramble
```

Schemas come from `schemars`-derived types, so your application also depends on `schemars` with the `derive` feature:

```toml
[dependencies]
schemars = { version = "1", features = ["derive"] }
```

Register the provider in your application's provider list. The provider registers the `Scramble` service, the `scramble:export` command, and the live docs routes:

```rust
use rupirate::scramble::ScrambleServiceProvider;

fn register(providers: &mut laravel::foundation::Providers) {
    providers.add(ScrambleServiceProvider);
}
```

The examples in this guide use the facade path `rupirate::scramble::...`; with a direct install, replace that prefix with `rupirate_scramble::...`.

## Getting Started

Define the types your API exchanges, register metadata for the handlers that need it, and snapshot the document in `main` so the live routes can serve it:

```rust
use rupirate::scramble::{Operation, Scramble};
use serde::Serialize;

#[derive(Serialize, schemars::JsonSchema)]
struct Address {
    street: String,
    city: String,
}

#[derive(Serialize, schemars::JsonSchema)]
struct CreateUser {
    name: String,
    email: String,
}

#[derive(Serialize, schemars::JsonSchema)]
struct User {
    id: i64,
    name: String,
    address: Address,
}

async fn document_api(app: &laravel::Application) {
    let scramble = app.resolve::<Scramble>().await;

    scramble.operation(
        "app::http::handlers::users::store",
        Operation::new()
            .summary("Create a user")
            .tag("users")
            .request_body::<CreateUser>()
            .responds::<User>(201, "Created")
            .validation_error_response(),
    );

    // With SCRAMBLE_SERVE_DOCS=true, serve the document live
    // at /docs/api.json and /docs/api.
    scramble.snapshot(app);
}
```

The handler key is the handler's module path, the same path the route table reports for the route. The list and show routes need no metadata to appear; add summaries and schemas for them the same way when you want them richer. The nested `Address` type becomes a component schema, referenced from `User`, so shared types are described once.

To write the document to a file for API consumers:

```bash
cargo run -- scramble:export
```

That writes `openapi.json` and reports how many paths it exported. Everything after this section is detail: what routes get automatically, how metadata and schemas work, security, exporting, serving, and validation.

## Generating the document

Generation is a pure step from routes plus registered metadata to a document. The provider, the export command, and the live routes all use it, and `Scramble::document` exposes it in code.

### What every route gets

Each registered route becomes an operation on its path:

- Path parameters come from the URI. `{id}` becomes a required string parameter named `id`; a constraint such as `{id:\d+}` names the parameter before the colon.
- The default `operationId` is the method and URI slug, such as `get_api_users_id`. It contains no handler module path, so renaming a module does not rename your operations.
- A route with no documented responses gets a `200` response described as `OK`.
- An `ANY` route documents six operations: `get`, `post`, `put`, `patch`, `delete`, and `options`. `HEAD` is never documented, because every `GET` operation already implies it.
- A URI without a leading slash is normalized instead of producing an invalid path key.

Registered metadata merges over this automatic operation. A path parameter your metadata redeclares, for example to give it a description or a non-string schema, replaces the automatic one and stays required, because an optional path parameter would make the document invalid.

### Optional path parameters

An optional segment expands into one path per combination. `/users/{id?}` documents both `/users` and `/users/{id}`, each with the parameters its form carries. Expansion is capped: a route with so many optional segments that the combinations explode documents the form with every segment required, which is always a valid path.

### Domain-bound routes

A route bound to a domain documents that domain as the operation's server. A tenant route on `{tenant}.example.com` gets the server `https://{tenant}.example.com`, with `tenant` declared as a server variable. A domain pattern that could reshape the URL, carrying a slash, an `@`, or whitespace, is not turned into a server at all.

OpenAPI has one operation slot per path and method. When the same path and method exist on several domains, the first operation is kept and the other domains are recorded as its servers, so no domain is silently lost.

### Duplicate operation ids

Operation ids are unique in the finished document, including ids your metadata sets by hand. A duplicate gains a numeric suffix: the second `createUser` becomes `createUser__2`. Client generators key methods by operation id, so the document never hands them a collision.

### Excluding routes

`SCRAMBLE_EXCLUDE_PATHS` lists URI patterns kept out of the document, comma-separated. A pattern ending in `/*` excludes everything under that prefix, and the prefix itself; any other pattern excludes one exact URI, with trailing slashes ignored. The default, `/docs,/docs/*,/up`, keeps the docs routes and the health route out. Add your internal routes the same way:

```dotenv
SCRAMBLE_EXCLUDE_PATHS=/docs,/docs/*,/up,/internal/*
```

An exclude prefix matches whole segments: `/docs/*` excludes `/docs/api` and never swallows a route named `/docsify`.

## Operation metadata

`Scramble::operation(handler, operation)` registers or replaces the metadata for one handler. `register_operations` takes several at once, `remove_operation` drops one, and `operations()` returns what is registered. An `Operation` is a builder: every method returns the operation, so metadata reads as one chain.

```rust
use rupirate::scramble::{Operation, Scramble};

async fn document_show(app: &laravel::Application) {
    let scramble = app.resolve::<Scramble>().await;
    scramble.operation(
        "app::http::handlers::users::show",
        Operation::new()
            .summary("Show a user")
            .description("Returns one user by id, including their address.")
            .operation_id("showUser")
            .tag("users")
            .not_found_response(),
    );
}
```

`summary` is the one-line label docs pages list; `description` is the longer text under it. `operation_id` overrides the generated id when your client generators want stable names of your choosing. `deprecated()` marks an operation your consumers should move away from, while it stays in the document until the route goes.

Metadata for a handler no route uses simply never appears. Registering metadata early, before routes are final, is safe.

## Request and response schemas

Schemas come from `schemars`-derived types. OpenAPI 3.1 is JSON Schema, so a derived schema slots straight into the document. Two cleanups happen on the way in: the `$schema` draft marker is dropped, and nested types are hoisted into `components.schemas` with their references rewritten, so a type used by five operations is described once.

### Request bodies

`request_body::<T>()` documents a required JSON body described by `T`. `request_body_optional::<T>()` documents the same body as optional, for endpoints where the client may send no body at all.

```rust
use rupirate::scramble::Operation;
use serde::Serialize;

#[derive(Serialize, schemars::JsonSchema)]
struct UpdateUser {
    name: Option<String>,
    email: Option<String>,
}

fn update_operation() -> Operation {
    Operation::new()
        .summary("Update a user")
        .request_body_optional::<UpdateUser>()
        .response(204, "Updated")
}
```

Field types, optionality, and doc comments on the struct become the schema your consumers see. Describe the type once, in code, and the document follows it.

### Responses

`responds::<T>(status, description)` documents a response whose JSON body is described by `T`. `response(status, description)` documents a response with no body. Document every status your handler can return; the automatic `200` appears only when an operation documents no responses at all.

```rust
use rupirate::scramble::Operation;
use serde::Serialize;

#[derive(Serialize, schemars::JsonSchema)]
struct User {
    id: i64,
    name: String,
}

fn show_operation() -> Operation {
    Operation::new()
        .summary("Show a user")
        .responds::<User>(200, "The user")
        .not_found_response()
}
```

## Query parameters

### One parameter at a time

`query_param::<T>(name)` adds a query parameter whose schema comes from a `schemars` type, so `query_param::<u32>("page")` documents an integer page parameter. For full control, `parameter(Parameter::query::<T>(name).description(...).required())` builds the parameter explicitly.

```rust
use rupirate::scramble::{Operation, Parameter};

fn list_operation() -> Operation {
    Operation::new()
        .summary("List users")
        .query_param::<u32>("page")
        .parameter(
            Parameter::query::<String>("search")
                .description("Matches name and email"),
        )
}
```

### A whole struct at once

`query_params::<T>()` turns each field of a struct into a query parameter: required when the struct lists the field as required, with the field's description and schema. This is the shape for list endpoints with a filter struct your handler already deserializes.

```rust
use rupirate::scramble::Operation;
use schemars::JsonSchema;

#[derive(JsonSchema)]
struct ListUsers {
    /// Page number, starting at 1.
    page: Option<u32>,
    /// Matches name and email.
    search: Option<String>,
    /// Only users in this city.
    city: Option<String>,
}

fn list_operation() -> Operation {
    Operation::new()
        .summary("List users")
        .query_params::<ListUsers>()
}
```

A type that is not a struct with properties adds nothing. A query parameter cannot shadow a path parameter of the same name; the path parameter stands.

### Header and cookie parameters

`Parameter::header(name)` and `Parameter::cookie(name)` document string parameters in those locations, optional until you call `required()`. `Parameter::path(name)` redeclares a path parameter when you want its description or schema changed; it stays required whatever you set.

```rust
use rupirate::scramble::{Operation, Parameter};

fn export_operation() -> Operation {
    Operation::new()
        .summary("Export users")
        .parameter(Parameter::header("X-Export-Format").description("csv or json"))
        .parameter(Parameter::path("id").description("The user id"))
}
```

## Error responses

Four helpers document the error responses Laravel Rust sends, each only when the operation does not already document that status:

| Helper | Status | Shape |
|---|---|---|
| `validation_error_response()` | `422` | `{"message": ..., "errors": {"field": ["..."]}}` |
| `unauthorized_response()` | `401` | Authentication required |
| `forbidden_response()` | `403` | Authenticated but not allowed |
| `not_found_response()` | `404` | Resource not found |

Add them where the handler can actually produce them. A create endpoint that validates input documents its `422`; a show endpoint documents its `404`. Your own `responds` or `response` for the same status wins over the helper, so a custom error shape is never overwritten.

## Security

### Bearer auth for every operation

Set `SCRAMBLE_BEARER_AUTH=true` and the document gains a `bearerAuth` HTTP security scheme, required at the document level for every operation that does not declare its own security. This is the setting for an API where every endpoint takes a token.

### Security from your routes

A route behind the framework's authentication middleware requires bearer auth in the document automatically, unless its registered metadata declares its own security. The scheme is added to the components whenever anything requires it. Your protected routes document themselves as protected; your public routes stay public.

### Security per operation

`requires_bearer_auth()` requires the scheme for one operation. `requires_security_scheme(name)` requires a named scheme with no scopes; the scheme itself must exist in the document's components, which `bearerAuth` does whenever the setting above or an authenticated route adds it.

```rust
use rupirate::scramble::Operation;

fn delete_operation() -> Operation {
    Operation::new()
        .summary("Delete a user")
        .requires_bearer_auth()
        .response(204, "Deleted")
        .unauthorized_response()
        .forbidden_response()
}
```

## Tags

`tag(name)` groups an operation on the docs page. Every tag operations use is collected into the document's `tags` block, sorted and deduplicated, so the page's navigation matches the operations exactly. Tag by resource (`users`, `orders`) and the page reads like your API.

## Exporting the document

```bash
cargo run -- scramble:export
cargo run -- scramble:export --output docs/openapi.json --ui
```

The command builds the document from the application's routes and registered metadata, writes it as pretty JSON, and reports the path count. `--output` overrides `SCRAMBLE_OUTPUT`; parent directories are created. `--ui` also writes a `docs.html` next to the JSON that renders it with Scalar, titled by `SCRAMBLE_UI_TITLE`. Writes are atomic, through a sibling temp file and rename, so a reader never sees a half-written document.

Export in CI and commit the document, and API changes show up in review as document diffs. Export at deploy time and publish it where your consumers and client generators fetch it.

**Note:** The exported docs page loads Scalar from a CDN and points at the JSON file next to it. The JSON is self-contained; serve both files together, or render the JSON with your own tooling.

## Serving the document live

With `SCRAMBLE_SERVE_DOCS=true`, the provider registers two routes: `GET /docs/api.json` serves the document as JSON, and `GET /docs/api` serves the Scalar page with the document embedded in it, so the page needs no separate file. Both answer with `Cache-Control: no-store`, because the document maps your whole API surface.

The live routes serve a snapshot. The route table lives on `Application`, not in request handlers, so the application takes the snapshot in `main`, after booting and registering metadata:

```rust
use rupirate::scramble::Scramble;

async fn serve(app: laravel::Application) {
    app.resolve::<Scramble>().await.snapshot(&app);
    // Then run the application as usual.
}
```

Until the first snapshot, both routes answer `503` with a message naming the missing call, so a forgotten snapshot fails loudly instead of serving an empty document. Routes or metadata registered after the snapshot appear only when `snapshot` runs again; `has_snapshot()` and `snapshot_document()` expose the state in code.

### Custom docs paths

`SCRAMBLE_DOCS_JSON_PATH` and `SCRAMBLE_DOCS_UI_PATH` move the live routes; an empty value disables that route. Paths are normalized to start with `/`, and a value carrying whitespace or control characters registers no route rather than an unmatchable one. When both paths are the same, the JSON document wins. For paths the settings cannot express, turn the provider's routes off and register the handlers yourself: `rupirate::scramble::handlers::api_json` and `api_docs` are ordinary handlers.

An application route on a docs path fails at startup, the same as any duplicate route. Move the docs path or the application route; the document never silently shadows your API.

### Turning the live routes on

Live docs are off by default. Set `SCRAMBLE_SERVE_DOCS=true` to register the docs routes; they are unauthenticated, so only serve them where mapping the API surface publicly is intended. The export command and `Scramble::document` keep working. This is the production shape when the document is published as a file and the running application should not map its own API surface.

## Building the document in code

`Scramble::document(&app)` builds the document from the application's routes. `document_from(&route_table)` builds from a route table you hold. The free `generate(routes, operations, config)` function builds from `DocumentedRoute` values with no application at all, which is how the generator is tested and how a build step can document routes it assembles itself.

```rust
use rupirate::scramble::{generate, DocumentedRoute, ScrambleConfig};
use std::collections::HashMap;

fn document_one_route(config: &ScrambleConfig) -> String {
    let routes = vec![DocumentedRoute {
        methods: vec!["GET".to_string()],
        uri: "/api/users/{id}".to_string(),
        handler: "app::http::handlers::users::show".to_string(),
        domain: None,
        middleware: Vec::new(),
    }];
    let document = generate(&routes, &HashMap::new(), config);
    document.to_json().expect("openapi document serializes")
}
```

`OpenApi` is a plain struct: `info`, `servers`, `paths`, `components`, `security`, and `tags` are public fields, and `to_json()` serializes it the way the export command writes it. Server URLs from configuration are filtered to HTTP(S) and relative URLs; anything else is dropped rather than published where clients send credentials.

## Validating the document

`document.validate()` returns every problem OpenAPI consumers reject: duplicate or missing operation ids, path parameters declared but absent from the path or present but undeclared, parameter locations outside `path`, `query`, `header`, and `cookie`, response keys that are not a status code or `default`, operations with no responses, and server URLs with a non-HTTP(S) scheme. An empty list means the document passes these checks. It is a guard rail for your own edits and metadata, not a full OpenAPI validator; run your consumers' validator in CI for the whole specification.

```rust
use rupirate::scramble::Scramble;

async fn check_document(app: &laravel::Application) {
    let document = app.resolve::<Scramble>().await.document(app);
    let problems = document.validate();
    assert!(problems.is_empty(), "document problems: {problems:?}");
}
```

## Configuration

| Variable | Default | Purpose |
|---|---|---|
| `SCRAMBLE_TITLE` | `API Documentation` | Document `info.title` |
| `SCRAMBLE_VERSION` | `1.0.0` | Document `info.version` |
| `SCRAMBLE_DESCRIPTION` | (empty) | Document `info.description`; omitted when empty |
| `SCRAMBLE_SERVERS` | (empty) | Comma-separated server URLs; empty means no `servers` entry |
| `SCRAMBLE_OUTPUT` | `openapi.json` | Default export path |
| `SCRAMBLE_EXCLUDE_PATHS` | `/docs,/docs/*,/up` | Comma-separated excluded URI patterns |
| `SCRAMBLE_BEARER_AUTH` | `false` | Require bearer auth on every operation |
| `SCRAMBLE_UI_TITLE` | `API Documentation` | Docs page title |
| `SCRAMBLE_SERVE_DOCS` | `false` | Register the live docs routes (unauthenticated; opt in explicitly) |
| `SCRAMBLE_DOCS_JSON_PATH` | `/docs/api.json` | Live JSON route path; empty disables it |
| `SCRAMBLE_DOCS_UI_PATH` | `/docs/api` | Live docs page path; empty disables it |

## API Reference

### Scramble

| Method | Purpose |
|---|---|
| `operation(handler, operation)` | Register or replace one handler's metadata |
| `register_operations(iterable)` | Register several handlers at once |
| `remove_operation(handler)` | Drop one handler's metadata |
| `operations()` | The registered metadata, by handler path |
| `document(app)` | Build the document from the application's routes |
| `document_from(route_table)` | Build from a route table |
| `snapshot(app)` | Take the snapshot the live routes serve |
| `snapshot_document()` / `has_snapshot()` | The snapshot state |
| `config()` | The package configuration |

### Operation

| Method | Purpose |
|---|---|
| `new()` | An empty operation |
| `summary(text)` / `description(text)` | The label and the longer text |
| `operation_id(id)` | Override the generated id |
| `tag(name)` | Group the operation on the docs page |
| `deprecated()` | Mark the operation deprecated |
| `parameter(parameter)` | Add a built parameter |
| `query_param::<T>(name)` | A query parameter with a typed schema |
| `query_params::<T>()` | One query parameter per struct field |
| `request_body::<T>()` / `request_body_optional::<T>()` | The JSON request body |
| `responds::<T>(status, description)` | A response with a typed JSON body |
| `response(status, description)` | A response with no body |
| `validation_error_response()` | The `422` validation shape |
| `unauthorized_response()` / `forbidden_response()` / `not_found_response()` | The standard error responses |
| `requires_bearer_auth()` | Require the `bearerAuth` scheme |
| `requires_security_scheme(name)` | Require a named scheme |

### Parameter

| Method | Purpose |
|---|---|
| `path(name)` | A required path parameter |
| `query::<T>(name)` | A query parameter with a typed schema |
| `header(name)` / `cookie(name)` | String parameters in those locations |
| `description(text)` | What the parameter means |
| `required()` | Mark the parameter required |

### OpenApi

| Member | Purpose |
|---|---|
| `openapi` / `info` / `servers` / `paths` | The document's core blocks |
| `components` / `security` / `tags` | Schemas and schemes, document security, tag list |
| `to_json()` | Pretty JSON, as the export writes it |
| `validate()` | The problems OpenAPI consumers reject |

## Limitations

- The document is only as rich as the metadata you register. Routes without metadata appear with path parameters, a default operation id, and a `200` response; summaries and schemas are yours to add.
- The live routes serve a snapshot taken in `main`. Routes or metadata registered after the snapshot appear only when you snapshot again, and the routes answer `503` until the first snapshot.
- The docs page loads Scalar from a CDN. The JSON document itself is self-contained; an offline docs page needs your own renderer.
- `HEAD` operations are not documented; every `GET` operation already implies them.
- One operation slot exists per path and method. The same route on several domains keeps the first operation and records the other domains as its servers.
- `validate()` checks the mistakes consumers reject most often. It is not a full OpenAPI validator.

## License

MIT. See [LICENSE](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-scramble/LICENSE).
