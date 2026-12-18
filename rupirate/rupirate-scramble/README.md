# rupirate-scramble

Auto-generated OpenAPI documentation for Laravel Rust, from the application's route table.

Scramble reads the routes your application registers and turns them into an **OpenAPI 3.1** document. Every route appears automatically, with its path parameters and a default `operationId`. You add summaries, request and response schemas, tags, and security by registering `Operation` metadata for a handler on the `Scramble` service. It is inspired by [dedoc/scramble](https://github.com/dedoc/scramble) for Laravel PHP, rebuilt natively in Rust. It is not affiliated with Dedoc or Laravel.

## Features

- OpenAPI 3.1 document generated from the route table, with path parameters and optional-parameter expansion.
- Live docs routes `GET /docs/api.json` and `GET /docs/api` (Scalar UI) served from a snapshot.
- `scramble:export` command that writes the document, with `--ui` for a static Scalar page.
- Request and response schemas from `schemars` types, with nested types hoisted into `components.schemas`.
- Query parameters expanded from a struct, plus 401, 403, 404, and 422 response helpers.
- Bearer auth from config, per-operation security, or routes behind `Authenticate` middleware.
- Domain-bound routes documented with per-operation servers and variables.
- `OpenApi::validate()` checks the document for duplicate operation ids, undeclared path parameters, and other consumer-rejected mistakes.
- Configurable excludes, servers, title, and version.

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

Register the provider:

```rust
Application::configure().with_providers(|providers| {
    providers.add(rupirate::scramble::ScrambleServiceProvider);
})
```

## Quick Start
The examples below use the rupirate facade, the recommended way to use this package.

```rust
use rupirate::scramble::{Operation, Scramble};

// Register metadata for a handler, in a booted callback or in main.
app.resolve::<Scramble>().await.operation(
    "app::http::handlers::users::store",
    Operation::new()
        .summary("Create a user")
        .tag("users")
        .request_body::<CreateUser>()
        .responds::<User>(201, "Created"),
);

// Take a snapshot so GET /docs/api.json and GET /docs/api serve it.
app.resolve::<Scramble>().await.snapshot(&app);
```

`CreateUser` and `User` are ordinary structs deriving `schemars::JsonSchema`. Visit `/docs/api` for the docs page, or run `laravel scramble:export` to write `openapi.json` instead.

## Configuration

| Field | Env | Default |
|---|---|---|
| `title` | `SCRAMBLE_TITLE` | `API Documentation` |
| `version` | `SCRAMBLE_VERSION` | `1.0.0` |
| `description` | `SCRAMBLE_DESCRIPTION` | _(empty)_ |
| `servers` | `SCRAMBLE_SERVERS` | _(empty)_: comma-separated URLs |
| `output_path` | `SCRAMBLE_OUTPUT` | `openapi.json` |
| `exclude_paths` | `SCRAMBLE_EXCLUDE_PATHS` | `/docs,/docs/*,/up` |
| `bearer_auth` | `SCRAMBLE_BEARER_AUTH` | `false` |
| `ui_title` | `SCRAMBLE_UI_TITLE` | `API Documentation` |
| `serve_docs` | `SCRAMBLE_SERVE_DOCS` | `true` |
| `docs_json_path` | `SCRAMBLE_DOCS_JSON_PATH` | `/docs/api.json` |
| `docs_ui_path` | `SCRAMBLE_DOCS_UI_PATH` | `/docs/api` |

## Documentation

See [DOCUMENTATION.md](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-scramble/DOCUMENTATION.md) for the full guide.

## Limitations

- No inference of validation rules or handler return types: Rust has no runtime reflection over handlers, and the framework's `Rule` type exposes no public introspection, so schemas come from the `schemars` types you register.
- The live routes serve a snapshot taken in `main`, not a document generated per request: the framework exposes the route table on `Application` but not to request handlers.
- The Scalar docs pages load Scalar from a CDN, so they need network access to render.
- Tags are names only: tag descriptions are not supported.

## License

MIT. See `LICENSE`.
