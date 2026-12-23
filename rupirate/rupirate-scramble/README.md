# rupirate-scramble

[![Crates.io](https://img.shields.io/crates/v/rupirate-scramble.svg)](https://crates.io/crates/rupirate-scramble)
[![Downloads](https://img.shields.io/crates/d/rupirate-scramble.svg)](https://crates.io/crates/rupirate-scramble)
[![License](https://img.shields.io/crates/l/rupirate-scramble.svg)](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-scramble/LICENSE)
[![docs.rs](https://docs.rs/rupirate-scramble/badge.svg)](https://docs.rs/rupirate-scramble)

Scramble reads the routes your Laravel Rust application registers and turns them into an OpenAPI 3.1 document. Every route appears automatically, with its path parameters, a default `operationId`, and a default `200` response. You add the parts a route table cannot know, summaries, request and response schemas, tags, and security, by registering `Operation` metadata for a handler on the `Scramble` service. Export the document to a file for your API consumers, or serve it live with a Scalar docs page.

## Features

- **Routes document themselves.** Path parameters, optional segments, domain-bound routes, and `ANY` routes all become valid OpenAPI paths and operations, with unique operation ids.
- **Schemas from your types.** Request bodies, responses, and query parameters take their JSON Schema from `schemars`-derived structs; nested types are hoisted into `components.schemas`.
- **Metadata where it matters.** Summaries, descriptions, tags, deprecation, and per-operation security, registered per handler and merged over the automatic operation.
- **Security that follows your routes.** Routes behind the framework's authentication middleware require bearer auth in the document; one setting requires it everywhere.
- **Standard error responses in one call.** Validation `422`, `401`, `403`, and `404` responses with the shapes Laravel Rust actually sends.
- **Export or serve.** `scramble:export` writes `openapi.json` (and a Scalar page with `--ui`); the live routes serve the JSON and the docs page from a snapshot.
- **Exclusions by pattern.** The docs routes and the health route stay out of the document by default; add your own exact or prefix patterns.
- **A document you can check.** `validate()` reports duplicate operation ids, undeclared path parameters, and the other mistakes OpenAPI consumers reject.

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

Schemas come from `schemars`-derived types, so your application also depends on `schemars` with the `derive` feature.

Register the provider in your application's provider list:

```rust
use rupirate::scramble::ScrambleServiceProvider;

fn register(providers: &mut laravel::foundation::Providers) {
    providers.add(ScrambleServiceProvider);
}
```

The examples below use the facade path `rupirate::scramble::...`; with a direct install, replace that prefix with `rupirate_scramble::...`.

## Quick Start

Your shop API has three user routes. Register metadata for the create handler, snapshot the document in `main`, and the live docs routes serve it:

```rust
use rupirate::scramble::{Operation, Scramble};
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

    // With SCRAMBLE_SERVE_DOCS=true, serve it live at /docs/api.json and /docs/api.
    scramble.snapshot(app);
}
```

Every other route is already in the document with its path parameters and a default operation id; the metadata above enriches the one operation. To write the document to a file instead, or as well:

```bash
cargo run -- scramble:export
cargo run -- scramble:export --output docs/openapi.json --ui
```

The first command writes `openapi.json`; the second writes the JSON where you asked and a Scalar `docs.html` next to it. The exported document describes the same routes the live routes serve.

## Configuration

| Variable | Default | Purpose |
|---|---|---|
| `SCRAMBLE_TITLE` | `API Documentation` | Document `info.title` |
| `SCRAMBLE_VERSION` | `1.0.0` | Document `info.version` |
| `SCRAMBLE_DESCRIPTION` | (empty) | Document `info.description` |
| `SCRAMBLE_SERVERS` | (empty) | Comma-separated server URLs |
| `SCRAMBLE_OUTPUT` | `openapi.json` | Default export path |
| `SCRAMBLE_EXCLUDE_PATHS` | `/docs,/docs/*,/up` | Comma-separated excluded URI patterns |
| `SCRAMBLE_BEARER_AUTH` | `false` | Require bearer auth on every operation |
| `SCRAMBLE_UI_TITLE` | `API Documentation` | Docs page title |
| `SCRAMBLE_SERVE_DOCS` | `false` | Register the live docs routes (unauthenticated; opt in explicitly) |
| `SCRAMBLE_DOCS_JSON_PATH` | `/docs/api.json` | Live JSON route path; empty disables it |
| `SCRAMBLE_DOCS_UI_PATH` | `/docs/api` | Live docs page path; empty disables it |

## Documentation

The full guide covers what every route gets automatically, operation metadata, schemas, query parameters, error responses, security, exporting, the live routes, and the API reference: [DOCUMENTATION.md](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-scramble/DOCUMENTATION.md).

## Limitations

- The document is only as rich as the metadata you register. Routes without metadata appear with path parameters, a default operation id, and a `200` response; summaries and schemas are yours to add.
- The live routes serve a snapshot taken in `main`. Routes or metadata registered after the snapshot appear only when you snapshot again, and the routes answer `503` until the first snapshot.
- The docs page loads Scalar from a CDN. The JSON document itself is self-contained; an offline docs page needs your own renderer.
- `HEAD` operations are not documented; every `GET` operation already implies them.
- One operation slot exists per path and method. The same route on several domains keeps the first operation and records the other domains as its servers.

## License

MIT. See [LICENSE](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-scramble/LICENSE).
