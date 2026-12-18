use std::sync::Arc;

use laravel::config::{Config, Env};
use laravel::container::Registrar;
use laravel::foundation::ServiceProvider;
use laravel::http::middleware::{LimitBody, Throttle};

use crate::config::McpConfig;
use crate::limits::HARD_MAX_MESSAGE_BYTES;
use crate::server::McpServer;

/// Entry point for the MCP package.
///
/// Install it in an application with:
///
/// ```ignore
/// Application::configure().with_providers(|providers| {
///     providers.add(rupirate::mcp::McpServiceProvider);
/// })
/// ```
///
/// Then register your tools, resources, and prompts on the
/// injected [`McpServer`] from your own provider's `boot`, set
/// `MCP_TOKEN`, and point clients at `POST /mcp` or at
/// `cargo run -- mcp:serve` for stdio. The provider:
///
/// - discovers the [`McpConfig`] section from the environment,
/// - binds the configured [`McpServer`] in the container,
/// - registers `POST`/`GET`/`DELETE` on the configured path
///   without a middleware group (no CSRF or session), throttled
///   per client IP and body-limited while reading,
/// - and adds the `mcp:serve` and `mcp:list` commands.
///
/// With no `MCP_TOKEN` and no custom authenticator the endpoint
/// fails closed with 503; it never serves tools anonymously by
/// default.
pub struct McpServiceProvider;

impl ServiceProvider for McpServiceProvider {
    fn config(&self, config: &mut Config, env: &Env) {
        config.discover(env!("CARGO_CRATE_NAME"), env);
    }

    fn register(&self, app: &mut Registrar) {
        let config = app.config().section::<McpConfig>().clone();
        let server = config
            .server()
            .unwrap_or_else(|error| panic!("invalid mcp configuration: {error}"));
        let path = config
            .endpoint_path()
            .unwrap_or_else(|error| panic!("invalid mcp configuration: {error}"));
        let http_enabled = config.http_enabled;
        let body_limit = config.max_message_bytes.min(HARD_MAX_MESSAGE_BYTES);
        let throttle = config.http_throttle_per_minute.max(1);
        app.instance_as::<McpServer>(Arc::new(server));
        app.commands()
            .add::<crate::commands::Serve>()
            .add::<crate::commands::List>();
        if http_enabled {
            app.routing().routes(move |route| {
                route
                    .post(&path, crate::http::post)
                    .middleware(Throttle::per_minute(throttle).bucket("mcp"))
                    .middleware(LimitBody::bytes(body_limit));
                route
                    .get(&path, crate::http::get)
                    .middleware(Throttle::per_minute(throttle).bucket("mcp"));
                route
                    .delete(&path, crate::http::delete)
                    .middleware(Throttle::per_minute(throttle).bucket("mcp"));
            });
        }
    }
}
