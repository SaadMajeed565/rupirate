//! The `Scramble` service: the package's in-memory state.
//!
//! It holds the configuration and the operation metadata the application
//! registers for its handlers. The service is framework-free apart from
//! [`Scramble::document`], which reads the application's route table.

use std::collections::HashMap;
use std::sync::RwLock;

use laravel::routing::RouteTable;
use laravel::Application;

use crate::config::ScrambleConfig;
use crate::document::{OpenApi, Operation};
use crate::generator::{generate, DocumentedRoute};

/// The scramble service, registered as a singleton by the provider.
///
/// Register metadata for a handler with [`Scramble::operation`]:
///
/// ```ignore
/// app.resolve::<Scramble>().await.operation(
///     "app::http::handlers::users::store",
///     Operation::new()
///         .summary("Create a user")
///         .request_body::<CreateUser>()
///         .responds::<User>(201, "Created"),
/// );
/// ```
///
/// Then run `scramble:export` (or call [`Scramble::document`]) to get the
/// OpenAPI document for every route the application registered.
pub struct Scramble {
    config: ScrambleConfig,
    operations: RwLock<HashMap<String, Operation>>,
    snapshot: RwLock<Option<OpenApi>>,
}

impl Scramble {
    pub fn new(config: ScrambleConfig) -> Self {
        Self {
            config,
            operations: RwLock::new(HashMap::new()),
            snapshot: RwLock::new(None),
        }
    }

    /// The package's configuration.
    pub fn config(&self) -> &ScrambleConfig {
        &self.config
    }

    /// Register (or replace) the metadata for the handler at `handler`
    /// (the path `RouteInfo::handler` reports, e.g.
    /// `app::http::handlers::users::store`).
    pub fn operation(&self, handler: &str, operation: Operation) {
        self.operations
            .write()
            .unwrap_or_else(|e| e.into_inner())
            .insert(handler.to_owned(), operation);
    }

    /// Register metadata for several handlers at once.
    pub fn register_operations(
        &self,
        operations: impl IntoIterator<Item = (impl Into<String>, Operation)>,
    ) {
        let mut registered = self.operations.write().unwrap_or_else(|e| e.into_inner());
        for (handler, operation) in operations {
            registered.insert(handler.into(), operation);
        }
    }

    /// Remove the metadata registered for one handler, if any.
    pub fn remove_operation(&self, handler: &str) -> Option<Operation> {
        self.operations
            .write()
            .unwrap_or_else(|e| e.into_inner())
            .remove(handler)
    }

    /// The registered metadata, by handler path.
    pub fn operations(&self) -> HashMap<String, Operation> {
        self.operations
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    /// Build the OpenAPI document for the application's routes.
    ///
    /// This is the piece the live docs routes serve (from a snapshot taken
    /// with [`Scramble::snapshot`]) and `scramble:export` writes to a
    /// file. The provider cannot generate the document at request time:
    /// Laravel Rust exposes the route table on [`Application`] but not to
    /// request handlers, so the document is snapshotted once, in `main`,
    /// and the routes serve that snapshot.
    pub fn document(&self, app: &Application) -> OpenApi {
        self.document_from(app.routes())
    }

    /// Build the OpenAPI document from a route table.
    pub fn document_from(&self, routes: &RouteTable) -> OpenApi {
        let routes: Vec<DocumentedRoute> = routes.iter().map(DocumentedRoute::from).collect();
        generate(&routes, &self.operations(), &self.config)
    }

    /// Take a snapshot of the document, for the live docs routes
    /// (`GET /docs/api.json` and `GET /docs/api`) to serve. Call it once
    /// the application has booted and registered its operation metadata,
    /// usually in `main` after `Application::create()`:
    ///
    /// ```ignore
    /// let app = Application::configure().with_providers(|providers| {
    ///     providers.add(rupirate_scramble::ScrambleServiceProvider);
    /// }).create();
    /// app.resolve::<Scramble>().await.snapshot(&app);
    /// app.run()
    /// ```
    ///
    /// The snapshot is taken once: routes or metadata registered after
    /// it do not appear until `snapshot` runs again. Until the first
    /// snapshot, the live routes answer 503.
    pub fn snapshot(&self, app: &Application) {
        let document = self.document(app);
        *self
            .snapshot
            .write()
            .unwrap_or_else(|error| error.into_inner()) = Some(document);
    }

    /// The snapshotted document, if [`Scramble::snapshot`] has run.
    pub fn snapshot_document(&self) -> Option<OpenApi> {
        self.snapshot
            .read()
            .unwrap_or_else(|error| error.into_inner())
            .clone()
    }

    /// Whether [`Scramble::snapshot`] has run at least once.
    pub fn has_snapshot(&self) -> bool {
        self.snapshot
            .read()
            .unwrap_or_else(|error| error.into_inner())
            .is_some()
    }
}
