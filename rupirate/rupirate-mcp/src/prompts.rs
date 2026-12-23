//! Prompts: reusable, parameterized message templates.
//!
//! A prompt renders to messages a client feeds the model. Because
//! the rendered text is read as instruction, build it from your
//! own words and clearly delimited argument values; never splice
//! untrusted stored content into a prompt as if it were yours.
//! Arguments are bounded strings, validated before rendering.

use std::collections::BTreeMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, RwLock};

use serde_json::{json, Value};

use crate::auth::Principal;
use crate::content::PromptResult;
use crate::error::{validate_name, validate_scope, McpError};
use crate::tools::ToolContext;

/// One declared prompt argument.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PromptArgument {
    pub name: String,
    pub description: Option<String>,
    pub required: bool,
    /// Longest accepted value, in characters.
    pub max_length: usize,
}

impl PromptArgument {
    pub fn required(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            description: None,
            required: true,
            max_length: 4096,
        }
    }

    pub fn optional(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            description: None,
            required: false,
            max_length: 4096,
        }
    }

    pub fn description(mut self, description: impl Into<String>) -> Self {
        self.description = Some(description.into());
        self
    }

    pub fn max_length(mut self, max_length: usize) -> Self {
        self.max_length = max_length;
        self
    }

    fn to_json(&self) -> Value {
        let mut argument = json!({"name": self.name, "required": self.required});
        if let Some(description) = &self.description {
            argument["description"] = json!(description);
        }
        argument
    }
}

/// What a client learns about a prompt from `prompts/list`.
#[derive(Debug, Clone)]
pub struct PromptDefinition {
    pub name: String,
    pub title: Option<String>,
    pub description: String,
    pub arguments: Vec<PromptArgument>,
    pub required_scopes: Vec<String>,
}

impl PromptDefinition {
    pub fn new(name: impl Into<String>, description: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            title: None,
            description: description.into(),
            arguments: Vec::new(),
            required_scopes: Vec::new(),
        }
    }

    pub fn title(mut self, title: impl Into<String>) -> Self {
        self.title = Some(title.into());
        self
    }

    pub fn argument(mut self, argument: PromptArgument) -> Self {
        self.arguments.push(argument);
        self
    }

    pub fn requires(mut self, scope: impl Into<String>) -> Self {
        self.required_scopes.push(scope.into());
        self
    }

    fn validate(&self) -> Result<(), McpError> {
        validate_name("prompt", &self.name)?;
        if self.description.is_empty() || self.description.len() > 4096 {
            return Err(McpError::invalid(
                "prompt description must be 1 to 4096 characters",
            ));
        }
        if self.arguments.len() > 32 {
            return Err(McpError::invalid(
                "a prompt may declare at most 32 arguments",
            ));
        }
        for argument in &self.arguments {
            validate_name("prompt argument", &argument.name)?;
            if argument.max_length == 0 || argument.max_length > 65_536 {
                return Err(McpError::invalid(
                    "prompt argument max_length must be 1 to 65536",
                ));
            }
        }
        for scope in &self.required_scopes {
            validate_scope(scope)?;
        }
        Ok(())
    }

    /// Check supplied arguments: declared names only, required
    /// present, string values within bounds.
    pub(crate) fn validate_arguments(
        &self,
        supplied: &BTreeMap<String, String>,
    ) -> Result<(), Vec<String>> {
        let mut errors = Vec::new();
        for argument in &self.arguments {
            match supplied.get(&argument.name) {
                None if argument.required => {
                    errors.push(format!("arguments.{} is required", argument.name));
                }
                Some(value) if value.chars().count() > argument.max_length => {
                    errors.push(format!(
                        "arguments.{} must have at most {} characters",
                        argument.name, argument.max_length
                    ));
                }
                _ => {}
            }
        }
        for name in supplied.keys() {
            if !self.arguments.iter().any(|argument| &argument.name == name) {
                if name.len() <= 64 && name.chars().all(|c| !c.is_control()) {
                    errors.push(format!("arguments.{name} is not an allowed property"));
                } else {
                    errors.push("arguments has a property that is not allowed".to_owned());
                }
            }
        }
        if errors.is_empty() {
            Ok(())
        } else {
            Err(errors)
        }
    }

    pub(crate) fn to_json(&self) -> Value {
        let mut prompt = json!({
            "name": self.name,
            "description": self.description,
            "arguments": self.arguments.iter().map(PromptArgument::to_json).collect::<Vec<_>>(),
        });
        if let Some(title) = &self.title {
            prompt["title"] = json!(title);
        }
        prompt
    }
}

type PromptHandler = Arc<
    dyn Fn(
            ToolContext,
            BTreeMap<String, String>,
        ) -> Pin<Box<dyn Future<Output = Result<PromptResult, McpError>> + Send>>
        + Send
        + Sync,
>;

struct Entry {
    definition: PromptDefinition,
    handler: PromptHandler,
}

/// The prompt registry.
#[derive(Default)]
pub struct Prompts {
    entries: RwLock<BTreeMap<String, Entry>>,
}

impl Prompts {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn add<F, Fut>(&self, definition: PromptDefinition, handler: F) -> Result<(), McpError>
    where
        F: Fn(ToolContext, BTreeMap<String, String>) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Result<PromptResult, McpError>> + Send + 'static,
    {
        definition.validate()?;
        let mut entries = self.entries.write().unwrap_or_else(|e| e.into_inner());
        if entries.contains_key(&definition.name) {
            return Err(McpError::invalid(format!(
                "prompt {} is already registered",
                definition.name
            )));
        }
        if entries.len() >= 1024 {
            return Err(McpError::invalid("too many prompts"));
        }
        entries.insert(
            definition.name.clone(),
            Entry {
                definition,
                handler: Arc::new(move |context, args| Box::pin(handler(context, args))),
            },
        );
        Ok(())
    }

    pub fn is_empty(&self) -> bool {
        self.entries
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .is_empty()
    }

    pub fn names(&self) -> Vec<String> {
        self.entries
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .keys()
            .cloned()
            .collect()
    }

    pub(crate) fn visible(&self, principal: &Principal) -> Vec<PromptDefinition> {
        self.entries
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .values()
            .filter(|entry| principal.allows(&entry.definition.required_scopes))
            .map(|entry| entry.definition.clone())
            .collect()
    }

    pub(crate) fn get(
        &self,
        principal: &Principal,
        name: &str,
    ) -> Option<(PromptDefinition, PromptHandler)> {
        let entries = self.entries.read().unwrap_or_else(|e| e.into_inner());
        entries
            .get(name)
            .filter(|entry| principal.allows(&entry.definition.required_scopes))
            .map(|entry| (entry.definition.clone(), Arc::clone(&entry.handler)))
    }
}
