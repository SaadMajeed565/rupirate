//! Tools: functions an agent may call.
//!
//! Register a tool with [`Tools::add_typed`] for typed arguments
//! or [`Tools::add`] for raw JSON. Either way the tool declares a
//! name, a description the model reads, an [`InputSchema`] that is
//! both advertised and enforced, and the scopes a caller must hold.
//! A tool with no required scopes is visible to every authenticated
//! caller; give anything that reads private data or changes state
//! a scope, and mark it with [`ToolAnnotations`] so clients can
//! warn the user before a destructive call.

use std::collections::BTreeMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, RwLock};

use serde::de::DeserializeOwned;
use serde_json::{json, Value};

use crate::auth::Principal;
use crate::content::ToolResult;
use crate::error::{validate_name, validate_scope, McpError};
use crate::schema::InputSchema;

/// What a handler knows about its call.
#[derive(Debug, Clone)]
pub struct ToolContext {
    /// The verified caller. Check ownership against this, never
    /// against an identifier the arguments claim.
    pub principal: Principal,
    /// The transport the call arrived on: `"stdio"` or `"http"`.
    pub transport: &'static str,
}

/// Hints clients use to decide how much to trust a call. They are
/// advisory for the client; they do not replace scopes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ToolAnnotations {
    /// The tool does not modify anything.
    pub read_only: bool,
    /// The tool may delete or overwrite data.
    pub destructive: bool,
    /// Calling twice with the same arguments has no extra effect.
    pub idempotent: bool,
    /// The tool reaches outside the application (the open world).
    pub open_world: bool,
}

impl ToolAnnotations {
    pub fn read_only() -> Self {
        Self {
            read_only: true,
            ..Self::default()
        }
    }

    pub fn destructive() -> Self {
        Self {
            destructive: true,
            ..Self::default()
        }
    }

    fn to_json(self) -> Value {
        json!({
            "readOnlyHint": self.read_only,
            "destructiveHint": self.destructive,
            "idempotentHint": self.idempotent,
            "openWorldHint": self.open_world,
        })
    }
}

/// Everything a client learns about a tool from `tools/list`.
#[derive(Debug, Clone)]
pub struct ToolDefinition {
    pub name: String,
    pub title: Option<String>,
    pub description: String,
    pub input_schema: InputSchema,
    pub annotations: ToolAnnotations,
    /// Scopes a caller must hold to see or call this tool.
    pub required_scopes: Vec<String>,
}

impl ToolDefinition {
    pub fn new(name: impl Into<String>, description: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            title: None,
            description: description.into(),
            input_schema: InputSchema::object(),
            annotations: ToolAnnotations::default(),
            required_scopes: Vec::new(),
        }
    }

    pub fn title(mut self, title: impl Into<String>) -> Self {
        self.title = Some(title.into());
        self
    }

    pub fn input_schema(mut self, schema: InputSchema) -> Self {
        self.input_schema = schema;
        self
    }

    pub fn annotations(mut self, annotations: ToolAnnotations) -> Self {
        self.annotations = annotations;
        self
    }

    /// Require a scope. Call once per scope; all are required.
    pub fn requires(mut self, scope: impl Into<String>) -> Self {
        self.required_scopes.push(scope.into());
        self
    }

    fn validate(&self) -> Result<(), McpError> {
        validate_name("tool", &self.name)?;
        if self.description.is_empty() || self.description.len() > 4096 {
            return Err(McpError::invalid(
                "tool description must be 1 to 4096 characters",
            ));
        }
        for scope in &self.required_scopes {
            validate_scope(scope)?;
        }
        Ok(())
    }

    pub(crate) fn to_json(&self) -> Value {
        let mut tool = json!({
            "name": self.name,
            "description": self.description,
            "inputSchema": self.input_schema.to_json(),
            "annotations": self.annotations.to_json(),
        });
        if let Some(title) = &self.title {
            tool["title"] = json!(title);
        }
        tool
    }
}

/// A tool implementation. Most applications use
/// [`Tools::add_typed`] or [`Tools::add`] instead of implementing
/// this directly.
pub trait Tool: Send + Sync {
    fn definition(&self) -> &ToolDefinition;
    fn call<'a>(
        &'a self,
        context: ToolContext,
        arguments: Value,
    ) -> Pin<Box<dyn Future<Output = Result<ToolResult, McpError>> + Send + 'a>>;
}

struct ClosureTool<F> {
    definition: ToolDefinition,
    handler: F,
}

impl<F, Fut> Tool for ClosureTool<F>
where
    F: Fn(ToolContext, Value) -> Fut + Send + Sync,
    Fut: Future<Output = Result<ToolResult, McpError>> + Send + 'static,
{
    fn definition(&self) -> &ToolDefinition {
        &self.definition
    }

    fn call<'a>(
        &'a self,
        context: ToolContext,
        arguments: Value,
    ) -> Pin<Box<dyn Future<Output = Result<ToolResult, McpError>> + Send + 'a>> {
        Box::pin((self.handler)(context, arguments))
    }
}

/// The tool registry. One per server; register during application
/// boot. Registration is interior-mutable so a provider can add
/// tools after the server is in the container.
#[derive(Default)]
pub struct Tools {
    tools: RwLock<BTreeMap<String, Arc<dyn Tool>>>,
}

impl Tools {
    pub fn new() -> Self {
        Self::default()
    }

    /// Register a tool whose handler receives raw JSON arguments,
    /// already validated against the definition's schema.
    pub fn add<F, Fut>(&self, definition: ToolDefinition, handler: F) -> Result<(), McpError>
    where
        F: Fn(ToolContext, Value) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Result<ToolResult, McpError>> + Send + 'static,
    {
        self.register(Arc::new(ClosureTool {
            definition,
            handler,
        }))
    }

    /// Register a tool whose handler receives typed arguments.
    /// The schema is still declared explicitly, because the schema
    /// is what the model reads and what the server enforces; the
    /// typed struct is what your code reads. A mismatch between
    /// the two fails the call with a generic argument error, never
    /// a panic.
    ///
    /// ```ignore
    /// #[derive(serde::Deserialize)]
    /// struct SearchArgs { query: String, limit: Option<u32> }
    ///
    /// server.tools().add_typed(
    ///     ToolDefinition::new("search_orders", "Search orders by text")
    ///         .input_schema(InputSchema::object()
    ///             .required("query", Property::string().max_length(200))
    ///             .property("limit", Property::integer().minimum(1.0).maximum(50.0)))
    ///         .requires("orders:read")
    ///         .annotations(ToolAnnotations::read_only()),
    ///     |context, args: SearchArgs| async move {
    ///         Ok(ToolResult::text(format!("results for {}", args.query)))
    ///     },
    /// )?;
    /// ```
    pub fn add_typed<A, F, Fut>(
        &self,
        definition: ToolDefinition,
        handler: F,
    ) -> Result<(), McpError>
    where
        A: DeserializeOwned + Send + 'static,
        F: Fn(ToolContext, A) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Result<ToolResult, McpError>> + Send + 'static,
    {
        let handler = Arc::new(handler);
        self.add(definition, move |context, arguments| {
            let handler = Arc::clone(&handler);
            async move {
                let typed: A = serde_json::from_value(arguments)
                    .map_err(|_| McpError::public("The arguments do not match the tool schema."))?;
                handler(context, typed).await
            }
        })
    }

    /// Register a [`Tool`] implementation directly.
    pub fn register(&self, tool: Arc<dyn Tool>) -> Result<(), McpError> {
        tool.definition().validate()?;
        let mut tools = self.tools.write().unwrap_or_else(|e| e.into_inner());
        if tools.contains_key(&tool.definition().name) {
            return Err(McpError::invalid(format!(
                "tool {} is already registered",
                tool.definition().name
            )));
        }
        if tools.len() >= 1024 {
            return Err(McpError::invalid("too many tools"));
        }
        tools.insert(tool.definition().name.clone(), tool);
        Ok(())
    }

    /// Names of every registered tool, sorted.
    pub fn names(&self) -> Vec<String> {
        self.tools
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .keys()
            .cloned()
            .collect()
    }

    pub fn is_empty(&self) -> bool {
        self.tools
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .is_empty()
    }

    /// Definitions the principal may see, sorted by name.
    pub(crate) fn visible(&self, principal: &Principal) -> Vec<ToolDefinition> {
        self.tools
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .values()
            .filter(|tool| principal.allows(&tool.definition().required_scopes))
            .map(|tool| tool.definition().clone())
            .collect()
    }

    /// The tool, only if it exists and the principal may call it.
    /// Missing and forbidden answer identically.
    pub(crate) fn get(&self, principal: &Principal, name: &str) -> Option<Arc<dyn Tool>> {
        let tools = self.tools.read().unwrap_or_else(|e| e.into_inner());
        tools
            .get(name)
            .filter(|tool| principal.allows(&tool.definition().required_scopes))
            .cloned()
    }
}
