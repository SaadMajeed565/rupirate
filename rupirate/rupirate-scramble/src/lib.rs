//! Scramble — auto-generated OpenAPI documentation for Laravel Rust.
//!
//! In the spirit of dedoc/scramble for Laravel PHP: the package reads the
//! application's route table and turns it into an OpenAPI 3.1 document.
//! Routes appear automatically, with their path parameters; an app adds
//! summaries, request/response schemas (via `schemars`-derived types),
//! tags, and security by registering [`Operation`] metadata for a handler
//! on the [`Scramble`] service.
//!
//! ```ignore
//! app.resolve::<Scramble>().await.operation(
//!     "app::http::handlers::users::store",
//!     Operation::new()
//!         .summary("Create a user")
//!         .request_body::<CreateUser>()
//!         .responds::<User>(201, "Created"),
//! );
//! ```
//!
//! Export the document with `scramble:export` (add `--ui` for a Scalar
//! docs page), serve it live at `GET /docs/api.json` and `GET /docs/api`
//! after taking a snapshot with [`Scramble::snapshot`] in `main`, or
//! build it in code with [`Scramble::document`]. The live routes serve a
//! snapshot because Laravel Rust 0.2 exposes the route table on
//! `Application` but not to request handlers.

pub mod commands;
pub mod config;
pub mod document;
pub mod generator;
pub mod handlers;
pub mod provider;
pub mod schema;
pub mod service;
pub mod ui;

pub use config::ScrambleConfig;
pub use document::{OpenApi, Operation, Parameter};
pub use generator::{generate, DocumentedRoute};
pub use provider::ScrambleServiceProvider;
pub use service::Scramble;
