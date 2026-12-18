//! The `mcp:` console commands.

use std::sync::Arc;

use laravel::console::{clap, Console};
use laravel::container::Inject;

use crate::server::McpServer;
use crate::stdio::StdioTransport;

/// Serve the MCP server over stdio, for desktop and editor
/// clients that launch the application as a subprocess.
///
/// ```console
/// $ cargo run -- mcp:serve
/// ```
///
/// Stdout is the protocol channel: the command writes nothing
/// else there. Point your client's MCP configuration at this
/// command in your application directory.
#[derive(clap::Parser)]
#[command(name = "mcp:serve", about = "Serve the MCP server over stdio")]
pub struct Serve;

#[laravel::console::command]
impl Serve {
    async fn handle(
        self,
        _console: &mut Console,
        server: Inject<McpServer>,
    ) -> laravel::Result<()> {
        let transport = StdioTransport::new(Arc::from(server));
        transport
            .serve_stdio()
            .await
            .map_err(|error| laravel::Error::msg(error.to_string()))
    }
}

/// List the registered tools, resources, and prompts.
///
/// ```console
/// $ cargo run -- mcp:list
/// Tools:
///   search_orders
/// Resources:
///   app://about
/// Prompts:
///   summarize_order
/// ```
#[derive(clap::Parser)]
#[command(
    name = "mcp:list",
    about = "List registered MCP tools, resources, and prompts"
)]
pub struct List;

#[laravel::console::command]
impl List {
    async fn handle(self, console: &mut Console, server: Inject<McpServer>) -> laravel::Result<()> {
        console.info("Tools:");
        let tools = server.tools().names();
        if tools.is_empty() {
            console.info("  (none)");
        }
        for name in tools {
            console.info(format!("  {name}"));
        }
        console.info("Resources:");
        let resources = server.resources().uris();
        if resources.is_empty() {
            console.info("  (none)");
        }
        for uri in resources {
            console.info(format!("  {uri}"));
        }
        console.info("Prompts:");
        let prompts = server.prompts().names();
        if prompts.is_empty() {
            console.info("  (none)");
        }
        for name in prompts {
            console.info(format!("  {name}"));
        }
        Ok(())
    }
}
