//! Resources: read-only context an agent may fetch by URI.
//!
//! A resource is a fixed URI ([`Resources::add`]) or a template
//! with `{variable}` segments ([`Resources::add_template`], for
//! example `orders://{id}`). Template variables match one URI
//! segment each and are handed to your handler as strings; treat
//! them as hostile input, check ownership against the principal,
//! and never splice them into a file path or query unchecked.
//! A resource the caller may not read answers exactly like one
//! that does not exist.

use std::collections::BTreeMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, RwLock};

use serde_json::{json, Value};

use crate::auth::Principal;
use crate::content::ResourceContents;
use crate::error::{validate_scope, McpError};
use crate::tools::ToolContext;

/// What a client learns about a resource from `resources/list`.
#[derive(Debug, Clone)]
pub struct ResourceDefinition {
    pub uri: String,
    pub name: String,
    pub title: Option<String>,
    pub description: Option<String>,
    pub mime_type: String,
    pub required_scopes: Vec<String>,
}

impl ResourceDefinition {
    pub fn new(uri: impl Into<String>, name: impl Into<String>) -> Self {
        Self {
            uri: uri.into(),
            name: name.into(),
            title: None,
            description: None,
            mime_type: "text/plain".to_owned(),
            required_scopes: Vec::new(),
        }
    }

    pub fn title(mut self, title: impl Into<String>) -> Self {
        self.title = Some(title.into());
        self
    }

    pub fn description(mut self, description: impl Into<String>) -> Self {
        self.description = Some(description.into());
        self
    }

    pub fn mime_type(mut self, mime_type: impl Into<String>) -> Self {
        self.mime_type = mime_type.into();
        self
    }

    pub fn requires(mut self, scope: impl Into<String>) -> Self {
        self.required_scopes.push(scope.into());
        self
    }

    fn validate(&self, template: bool) -> Result<(), McpError> {
        validate_uri(&self.uri, template)?;
        if self.name.is_empty() || self.name.len() > 128 {
            return Err(McpError::invalid(
                "resource name must be 1 to 128 characters",
            ));
        }
        for scope in &self.required_scopes {
            validate_scope(scope)?;
        }
        Ok(())
    }

    pub(crate) fn to_json(&self, template: bool) -> Value {
        let mut resource = json!({
            "name": self.name,
            "mimeType": self.mime_type,
        });
        if template {
            resource["uriTemplate"] = json!(self.uri);
        } else {
            resource["uri"] = json!(self.uri);
        }
        if let Some(title) = &self.title {
            resource["title"] = json!(title);
        }
        if let Some(description) = &self.description {
            resource["description"] = json!(description);
        }
        resource
    }
}

/// A resource URI must carry a scheme, stay bounded, and contain
/// no whitespace or controls. Templates may add `{variable}`
/// segments with plain identifier names.
pub(crate) fn validate_uri(uri: &str, template: bool) -> Result<(), McpError> {
    let bad = || McpError::invalid("resource uri must be scheme://path, at most 512 characters");
    if uri.len() > 512 || uri.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err(bad());
    }
    let Some((scheme, rest)) = uri.split_once("://") else {
        return Err(bad());
    };
    if scheme.is_empty()
        || scheme.len() > 32
        || !scheme
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
        || rest.is_empty()
    {
        return Err(bad());
    }
    if !template && (uri.contains('{') || uri.contains('}')) {
        return Err(bad());
    }
    if template {
        for segment in rest.split('/') {
            if segment.contains('{') || segment.contains('}') {
                let inner = segment
                    .strip_prefix('{')
                    .and_then(|s| s.strip_suffix('}'))
                    .ok_or_else(bad)?;
                if inner.is_empty()
                    || inner.len() > 64
                    || !inner.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
                {
                    return Err(bad());
                }
            }
        }
    }
    Ok(())
}

type ResourceHandler = Arc<
    dyn Fn(
            ToolContext,
            BTreeMap<String, String>,
        ) -> Pin<Box<dyn Future<Output = Result<ResourceContents, McpError>> + Send>>
        + Send
        + Sync,
>;

struct Entry {
    definition: ResourceDefinition,
    template: bool,
    handler: ResourceHandler,
}

/// The resource registry, fixed URIs and templates together.
#[derive(Default)]
pub struct Resources {
    entries: RwLock<Vec<Entry>>,
}

impl Resources {
    pub fn new() -> Self {
        Self::default()
    }

    /// Register a resource at a fixed URI.
    pub fn add<F, Fut>(&self, definition: ResourceDefinition, handler: F) -> Result<(), McpError>
    where
        F: Fn(ToolContext) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Result<ResourceContents, McpError>> + Send + 'static,
    {
        self.register(definition, false, move |context, _vars| handler(context))
    }

    /// Register a resource template such as `orders://{id}`. The
    /// handler receives the matched variables by name.
    pub fn add_template<F, Fut>(
        &self,
        definition: ResourceDefinition,
        handler: F,
    ) -> Result<(), McpError>
    where
        F: Fn(ToolContext, BTreeMap<String, String>) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Result<ResourceContents, McpError>> + Send + 'static,
    {
        self.register(definition, true, handler)
    }

    fn register<F, Fut>(
        &self,
        definition: ResourceDefinition,
        template: bool,
        handler: F,
    ) -> Result<(), McpError>
    where
        F: Fn(ToolContext, BTreeMap<String, String>) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Result<ResourceContents, McpError>> + Send + 'static,
    {
        definition.validate(template)?;
        let mut entries = self.entries.write().unwrap_or_else(|e| e.into_inner());
        if entries
            .iter()
            .any(|entry| entry.definition.uri == definition.uri)
        {
            return Err(McpError::invalid(format!(
                "resource {} is already registered",
                definition.uri
            )));
        }
        if entries.len() >= 1024 {
            return Err(McpError::invalid("too many resources"));
        }
        entries.push(Entry {
            definition,
            template,
            handler: Arc::new(move |context, vars| Box::pin(handler(context, vars))),
        });
        Ok(())
    }

    pub fn is_empty(&self) -> bool {
        self.entries
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .is_empty()
    }

    pub fn uris(&self) -> Vec<String> {
        self.entries
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .map(|entry| entry.definition.uri.clone())
            .collect()
    }

    /// Fixed resources the principal may see.
    pub(crate) fn visible(&self, principal: &Principal) -> Vec<ResourceDefinition> {
        self.entries
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .filter(|entry| !entry.template)
            .filter(|entry| principal.allows(&entry.definition.required_scopes))
            .map(|entry| entry.definition.clone())
            .collect()
    }

    /// Templates the principal may see.
    pub(crate) fn visible_templates(&self, principal: &Principal) -> Vec<ResourceDefinition> {
        self.entries
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .filter(|entry| entry.template)
            .filter(|entry| principal.allows(&entry.definition.required_scopes))
            .map(|entry| entry.definition.clone())
            .collect()
    }

    /// Resolve a read: the handler and matched variables, only if
    /// the resource exists and the principal may read it.
    pub(crate) fn resolve(
        &self,
        principal: &Principal,
        uri: &str,
    ) -> Option<(ResourceHandler, BTreeMap<String, String>)> {
        if uri.len() > 512 || uri.chars().any(|c| c.is_whitespace() || c.is_control()) {
            return None;
        }
        let entries = self.entries.read().unwrap_or_else(|e| e.into_inner());
        // Exact match wins over any template.
        for entry in entries.iter().filter(|entry| !entry.template) {
            if entry.definition.uri == uri && principal.allows(&entry.definition.required_scopes) {
                return Some((Arc::clone(&entry.handler), BTreeMap::new()));
            }
        }
        for entry in entries.iter().filter(|entry| entry.template) {
            if !principal.allows(&entry.definition.required_scopes) {
                continue;
            }
            if let Some(vars) = match_template(&entry.definition.uri, uri) {
                return Some((Arc::clone(&entry.handler), vars));
            }
        }
        None
    }
}

/// Match a template against a URI, one segment per variable. A
/// variable never matches an empty segment, a slash, or a
/// traversal-looking value.
fn match_template(template: &str, uri: &str) -> Option<BTreeMap<String, String>> {
    let template_parts: Vec<&str> = template.split('/').collect();
    let uri_parts: Vec<&str> = uri.split('/').collect();
    if template_parts.len() != uri_parts.len() {
        return None;
    }
    let mut vars = BTreeMap::new();
    for (expected, actual) in template_parts.iter().zip(uri_parts.iter()) {
        if let Some(name) = expected.strip_prefix('{').and_then(|s| s.strip_suffix('}')) {
            if actual.is_empty()
                || actual.len() > 256
                || *actual == "."
                || *actual == ".."
                || actual.contains('\\')
                || actual.contains(['?', '#', ';'])
                || encoded_traversal(actual)
            {
                return None;
            }
            vars.insert(name.to_owned(), (*actual).to_owned());
        } else if expected != actual {
            return None;
        }
    }
    Some(vars)
}

/// Whether a template variable carries an encoded path
/// separator, dot, backslash, NUL, or URI delimiter, at any
/// encoding depth: `%2e`, `%2e%2e%2f`, `..%2f`, `%5c`, `%00`,
/// double-encoded `%252f` / `%252e`, overlong UTF-8 `%c0%af`
/// (a `/` some decoders still accept), and legacy `%u2215`.
/// A handler that decodes the variable before splicing it into a
/// path must not receive a traversal the literal checks waved
/// through, so percent-decoding is repeated (bounded) and any
/// dangerous byte produced by decoding rejects the variable.
/// Literal dots stay allowed (`readme.txt`); an *encoded* dot
/// does not, because only a decoder downstream would see it.
fn encoded_traversal(value: &str) -> bool {
    let lower = value.to_ascii_lowercase();
    if lower.contains("%u") {
        return true;
    }
    let mut current: Vec<u8> = value.bytes().collect();
    for _ in 0..4 {
        // Overlong UTF-8 encodings of `/`, `\\`, and `.`.
        if current.windows(2).any(|pair| {
            matches!(
                pair,
                [0xc0, 0xaf] | [0xc1, 0x9c] | [0xc0, 0x9c] | [0xc0, 0xae]
            )
        }) {
            return true;
        }
        let mut decoded: Vec<u8> = Vec::with_capacity(current.len());
        let mut changed = false;
        let mut i = 0;
        while i < current.len() {
            if current[i] == b'%'
                && i + 2 < current.len()
                && current[i + 1].is_ascii_hexdigit()
                && current[i + 2].is_ascii_hexdigit()
            {
                let hex = |b: u8| -> u8 {
                    match b {
                        b'0'..=b'9' => b - b'0',
                        b'a'..=b'f' => b - b'a' + 10,
                        _ => b - b'A' + 10,
                    }
                };
                let byte = hex(current[i + 1]) * 16 + hex(current[i + 2]);
                if matches!(byte, b'/' | b'\\' | b'.' | 0 | b'?' | b'#' | b';')
                    || byte.is_ascii_control()
                {
                    return true;
                }
                decoded.push(byte);
                i += 3;
                changed = true;
            } else {
                decoded.push(current[i]);
                i += 1;
            }
        }
        if !changed {
            return false;
        }
        // A further decoding layer must not reveal a separator
        // or dot segment either (`%252f` -> `%2f` -> `/`); the
        // next loop iteration checks the bytes it produces.
        if decoded.windows(2).any(|pair| matches!(pair, [b'.', b'.'])) {
            return true;
        }
        current = decoded;
    }
    // Still changing after the bound: encoding depth itself is
    // the attack, refuse rather than guess.
    current.contains(&b'%')
}
