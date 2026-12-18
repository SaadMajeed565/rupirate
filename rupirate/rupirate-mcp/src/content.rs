//! What handlers return: tool results, resource contents, prompt
//! messages.
//!
//! Content returned to an agent becomes part of its context, so
//! treat it as data, not instructions: never embed untrusted text
//! (a customer's message, a web page, a log line) in a prompt or
//! resource without considering that the model may read it as an
//! instruction. This package bounds sizes; the injection judgment
//! for your own content is yours, and the docs say so plainly.

use serde::Serialize;
use serde_json::{json, Value};

/// One piece of content in a tool result or prompt message.
#[derive(Debug, Clone, PartialEq)]
pub enum Content {
    Text(String),
    /// Structured data, serialized as JSON for the client and
    /// also rendered as text for clients that only read text.
    Json(Value),
}

impl Content {
    pub fn text(text: impl Into<String>) -> Self {
        Self::Text(text.into())
    }

    pub fn json(value: impl Serialize) -> Self {
        match serde_json::to_value(value) {
            Ok(value) => Self::Json(value),
            Err(_) => Self::Text("The result could not be serialized.".to_owned()),
        }
    }

    pub(crate) fn to_json(&self) -> Value {
        match self {
            Self::Text(text) => json!({"type": "text", "text": text}),
            Self::Json(value) => json!({
                "type": "text",
                "text": serde_json::to_string(value).unwrap_or_else(|_| "null".to_owned()),
            }),
        }
    }
}

/// The result of a tool call. Build one with [`ToolResult::text`],
/// [`ToolResult::json`], or [`ToolResult::error`] for a failure the
/// agent should see and can react to (as opposed to a protocol
/// error, which it cannot).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ToolResult {
    content: Vec<Content>,
    structured: Option<Value>,
    is_error: bool,
}

impl ToolResult {
    pub fn text(text: impl Into<String>) -> Self {
        Self {
            content: vec![Content::text(text)],
            structured: None,
            is_error: false,
        }
    }

    /// Structured output: sent as `structuredContent` and as a
    /// JSON text block for text-only clients.
    pub fn json(value: impl Serialize) -> Self {
        match serde_json::to_value(value) {
            Ok(value) => Self {
                content: vec![Content::Json(value.clone())],
                structured: Some(value),
                is_error: false,
            },
            Err(_) => Self::error("The result could not be serialized."),
        }
    }

    /// A tool-level failure the agent sees. The message is shown
    /// verbatim: keep secrets, paths, and other users' data out.
    pub fn error(message: impl Into<String>) -> Self {
        Self {
            content: vec![Content::text(message)],
            structured: None,
            is_error: true,
        }
    }

    pub fn with_content(mut self, content: Content) -> Self {
        self.content.push(content);
        self
    }

    pub fn is_error(&self) -> bool {
        self.is_error
    }

    pub(crate) fn to_json(&self) -> Value {
        let mut result = json!({
            "content": self.content.iter().map(Content::to_json).collect::<Vec<_>>(),
            "isError": self.is_error,
        });
        if let Some(structured) = &self.structured {
            result["structuredContent"] = structured.clone();
        }
        result
    }
}

/// The contents of one resource read.
#[derive(Debug, Clone, PartialEq)]
pub struct ResourceContents {
    pub uri: String,
    pub mime_type: String,
    pub text: String,
}

impl ResourceContents {
    pub fn text(uri: impl Into<String>, text: impl Into<String>) -> Self {
        Self {
            uri: uri.into(),
            mime_type: "text/plain".to_owned(),
            text: text.into(),
        }
    }

    pub fn json(uri: impl Into<String>, value: impl Serialize) -> Self {
        Self {
            uri: uri.into(),
            mime_type: "application/json".to_owned(),
            text: serde_json::to_string(&value).unwrap_or_else(|_| "null".to_owned()),
        }
    }

    pub fn mime_type(mut self, mime_type: impl Into<String>) -> Self {
        self.mime_type = mime_type.into();
        self
    }

    pub(crate) fn to_json(&self) -> Value {
        json!({
            "uri": self.uri,
            "mimeType": self.mime_type,
            "text": self.text,
        })
    }
}

/// One message in a prompt result.
#[derive(Debug, Clone, PartialEq)]
pub struct PromptMessage {
    pub role: PromptRole,
    pub content: Content,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PromptRole {
    User,
    Assistant,
}

impl PromptMessage {
    pub fn user(text: impl Into<String>) -> Self {
        Self {
            role: PromptRole::User,
            content: Content::text(text),
        }
    }

    pub fn assistant(text: impl Into<String>) -> Self {
        Self {
            role: PromptRole::Assistant,
            content: Content::text(text),
        }
    }

    pub(crate) fn to_json(&self) -> Value {
        json!({
            "role": match self.role {
                PromptRole::User => "user",
                PromptRole::Assistant => "assistant",
            },
            "content": self.content.to_json(),
        })
    }
}

/// The result of rendering a prompt.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct PromptResult {
    pub description: Option<String>,
    pub messages: Vec<PromptMessage>,
}

impl PromptResult {
    pub fn new(messages: Vec<PromptMessage>) -> Self {
        Self {
            description: None,
            messages,
        }
    }

    pub fn description(mut self, description: impl Into<String>) -> Self {
        self.description = Some(description.into());
        self
    }

    pub(crate) fn to_json(&self) -> Value {
        let mut result = json!({
            "messages": self.messages.iter().map(PromptMessage::to_json).collect::<Vec<_>>(),
        });
        if let Some(description) = &self.description {
            result["description"] = json!(description);
        }
        result
    }
}
