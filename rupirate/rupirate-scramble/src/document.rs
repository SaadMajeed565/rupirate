//! The OpenAPI 3.1 document model.
//!
//! Plain serde structs, serialized with `serde_json`. Schemas inside the
//! document are JSON Schema values (OpenAPI 3.1 is JSON Schema), so an app
//! can attach a schema derived with `schemars` to any operation.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// An OpenAPI 3.1 document.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OpenApi {
    pub openapi: String,
    pub info: Info,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub servers: Vec<Server>,
    pub paths: BTreeMap<String, PathItem>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub components: Option<Components>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub security: Vec<BTreeMap<String, Vec<String>>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<Tag>,
}

impl OpenApi {
    pub fn new(info: Info) -> Self {
        Self {
            openapi: "3.1.0".to_owned(),
            info,
            servers: Vec::new(),
            paths: BTreeMap::new(),
            components: None,
            security: Vec::new(),
            tags: Vec::new(),
        }
    }

    /// Serialize the document to pretty JSON, as `scramble:export` writes it.
    pub fn to_json(&self) -> Result<String, serde_json::Error> {
        serde_json::to_string_pretty(self)
    }

    /// Check the document for the mistakes OpenAPI consumers reject:
    /// duplicate or missing operation ids, path parameters that are
    /// not declared (or declared but absent from the path), parameter
    /// locations outside `path`/`query`/`header`/`cookie`, response
    /// keys that are not a status code or `default`, operations with
    /// no responses, and server URLs with a non-http(s) scheme.
    /// Returns every problem found; an empty list means the document
    /// passes these checks. It is not a full OpenAPI validator.
    pub fn validate(&self) -> Vec<String> {
        let mut problems = Vec::new();
        if self.info.title.trim().is_empty() {
            problems.push("info.title is empty".to_string());
        }
        if self.info.version.trim().is_empty() {
            problems.push("info.version is empty".to_string());
        }
        for server in &self.servers {
            check_server_url(&server.url, &mut problems);
        }
        let mut operation_ids: std::collections::HashSet<&str> = Default::default();
        for (path, item) in &self.paths {
            if !path.starts_with('/') {
                problems.push(format!("path {path:?} does not start with '/'"));
            }
            let declared_in_path: Vec<&str> = path
                .split('/')
                .filter_map(|s| s.strip_prefix('{').and_then(|r| r.strip_suffix('}')))
                .collect();
            for (method, operation) in item.operations() {
                let where_ = format!("{method} {path}");
                match &operation.operation_id {
                    None => problems.push(format!("{where_}: missing operationId")),
                    Some(id) if !operation_ids.insert(id.as_str()) => {
                        problems.push(format!("{where_}: duplicate operationId {id:?}"));
                    }
                    _ => {}
                }
                if operation.responses.is_empty() {
                    problems.push(format!("{where_}: no responses"));
                }
                for status in operation.responses.keys() {
                    let valid = status == "default"
                        || status
                            .parse::<u16>()
                            .map(|code| (100..=599).contains(&code))
                            .unwrap_or(false);
                    if !valid {
                        problems.push(format!(
                            "{where_}: response key {status:?} is not a status code or 'default'"
                        ));
                    }
                }
                for parameter in &operation.parameters {
                    if !matches!(
                        parameter.location.as_str(),
                        "path" | "query" | "header" | "cookie"
                    ) {
                        problems.push(format!(
                            "{where_}: parameter {:?} has invalid location {:?}",
                            parameter.name, parameter.location
                        ));
                    }
                    if parameter.location == "path" {
                        if !parameter.required {
                            problems.push(format!(
                                "{where_}: path parameter {:?} is not required",
                                parameter.name
                            ));
                        }
                        if !declared_in_path.contains(&parameter.name.as_str()) {
                            problems.push(format!(
                                "{where_}: path parameter {:?} is not in the path",
                                parameter.name
                            ));
                        }
                    }
                }
                for name in &declared_in_path {
                    if !operation
                        .parameters
                        .iter()
                        .any(|p| p.location == "path" && p.name == *name)
                    {
                        problems.push(format!("{where_}: path parameter {name:?} is not declared"));
                    }
                }
                for server in &operation.servers {
                    check_server_url(&server.url, &mut problems);
                }
            }
        }
        problems
    }
}

fn check_server_url(url: &str, problems: &mut Vec<String>) {
    if !crate::generator::valid_server_url(url) {
        problems.push(format!(
            "server URL {url:?} is not https, loopback http, or a local relative path"
        ));
    }
}

/// The document's `info` block.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Info {
    pub title: String,
    pub version: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
}

/// One entry of the document's `servers` block.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Server {
    pub url: String,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub variables: BTreeMap<String, ServerVariable>,
}

/// One templated variable of a server URL, such as `{tenant}` in
/// `https://{tenant}.example.com`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ServerVariable {
    pub default: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
}

/// One entry of the document's `tags` block.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Tag {
    pub name: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
}

/// The operations on one path, keyed by HTTP method.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct PathItem {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub get: Option<Operation>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub put: Option<Operation>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub post: Option<Operation>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub delete: Option<Operation>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub options: Option<Operation>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub patch: Option<Operation>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub trace: Option<Operation>,
}

impl PathItem {
    /// Set the operation for `method` (`get`, `post`, ...). Unknown methods
    /// are ignored: OpenAPI has no slot for them.
    pub fn set(&mut self, method: &str, operation: Operation) {
        match method {
            "get" => self.get = Some(operation),
            "put" => self.put = Some(operation),
            "post" => self.post = Some(operation),
            "delete" => self.delete = Some(operation),
            "options" => self.options = Some(operation),
            "patch" => self.patch = Some(operation),
            "trace" => self.trace = Some(operation),
            _ => {}
        }
    }

    /// Every operation set on this path, with its method name.
    pub fn operations(&self) -> Vec<(&'static str, &Operation)> {
        [
            ("get", &self.get),
            ("put", &self.put),
            ("post", &self.post),
            ("delete", &self.delete),
            ("options", &self.options),
            ("patch", &self.patch),
            ("trace", &self.trace),
        ]
        .into_iter()
        .filter_map(|(method, operation)| operation.as_ref().map(|op| (method, op)))
        .collect()
    }

    /// The operation for `method`, if one is set.
    pub fn get_mut(&mut self, method: &str) -> Option<&mut Operation> {
        match method {
            "get" => self.get.as_mut(),
            "put" => self.put.as_mut(),
            "post" => self.post.as_mut(),
            "delete" => self.delete.as_mut(),
            "options" => self.options.as_mut(),
            "patch" => self.patch.as_mut(),
            "trace" => self.trace.as_mut(),
            _ => None,
        }
    }
}

/// The document's `components` block.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Components {
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub schemas: BTreeMap<String, Value>,
    #[serde(
        default,
        rename = "securitySchemes",
        skip_serializing_if = "BTreeMap::is_empty"
    )]
    pub security_schemes: BTreeMap<String, Value>,
}

/// One operation: what an app registers for a handler, and what the
/// generator writes into the document.
///
/// A route always contributes its path parameters and a default
/// `operationId`; everything else comes from what the app registers here.
/// Fields the app leaves empty stay out of the document.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Operation {
    #[serde(rename = "operationId", skip_serializing_if = "Option::is_none")]
    pub operation_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub parameters: Vec<Parameter>,
    #[serde(rename = "requestBody", skip_serializing_if = "Option::is_none")]
    pub request_body: Option<RequestBody>,
    pub responses: BTreeMap<String, Response>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub deprecated: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub security: Vec<BTreeMap<String, Vec<String>>>,
    /// Servers for this operation only, used for routes bound to a domain
    /// (for example `https://{tenant}.example.com`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub servers: Vec<Server>,
}

impl Operation {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn summary(mut self, summary: impl Into<String>) -> Self {
        self.summary = Some(summary.into());
        self
    }

    pub fn description(mut self, description: impl Into<String>) -> Self {
        self.description = Some(description.into());
        self
    }

    pub fn operation_id(mut self, operation_id: impl Into<String>) -> Self {
        self.operation_id = Some(operation_id.into());
        self
    }

    pub fn tag(mut self, tag: impl Into<String>) -> Self {
        self.tags.push(tag.into());
        self
    }

    pub fn deprecated(mut self) -> Self {
        self.deprecated = true;
        self
    }

    /// Add a parameter. A parameter the route itself contributes (a path
    /// parameter) is replaced when this one has the same name and location.
    pub fn parameter(mut self, parameter: Parameter) -> Self {
        if let Some(existing) = self
            .parameters
            .iter_mut()
            .find(|p| p.name == parameter.name && p.location == parameter.location)
        {
            *existing = parameter;
        } else {
            self.parameters.push(parameter);
        }
        self
    }

    /// A query parameter whose schema comes from a `schemars` type.
    pub fn query_param<T: schemars::JsonSchema>(self, name: &str) -> Self {
        self.parameter(Parameter::query::<T>(name))
    }

    /// The request body, as JSON described by a `schemars` type.
    pub fn request_body<T: schemars::JsonSchema>(self) -> Self {
        self.request_body_with::<T>(true)
    }

    /// The request body, as JSON described by a `schemars` type, but
    /// optional: the client may send no body at all.
    pub fn request_body_optional<T: schemars::JsonSchema>(self) -> Self {
        self.request_body_with::<T>(false)
    }

    fn request_body_with<T: schemars::JsonSchema>(mut self, required: bool) -> Self {
        self.request_body = Some(RequestBody {
            description: None,
            required,
            content: BTreeMap::from([(
                "application/json".to_owned(),
                MediaType {
                    schema: crate::schema::schema_for::<T>(),
                },
            )]),
        });
        self
    }

    /// One response, with no body.
    pub fn response(mut self, status: u16, description: impl Into<String>) -> Self {
        self.responses.insert(
            status.to_string(),
            Response {
                description: description.into(),
                content: None,
            },
        );
        self
    }

    /// The 422 response Laravel sends when request validation fails:
    /// `{"message": ..., "errors": {"field": ["..."]}}`. Only added when
    /// the operation does not already document a 422 response.
    pub fn validation_error_response(mut self) -> Self {
        self.responses.entry("422".to_owned()).or_insert(Response {
            description: "Validation failed".to_owned(),
            content: Some(BTreeMap::from([(
                "application/json".to_owned(),
                MediaType {
                    schema: serde_json::json!({
                        "type": "object",
                        "properties": {
                            "message": { "type": "string" },
                            "errors": {
                                "type": "object",
                                "additionalProperties": {
                                    "type": "array",
                                    "items": { "type": "string" }
                                }
                            }
                        },
                        "required": ["message", "errors"]
                    }),
                },
            )])),
        });
        self
    }

    /// A 401 response, for an operation that needs authentication. Only
    /// added when the operation does not already document a 401 response.
    pub fn unauthorized_response(mut self) -> Self {
        self.responses.entry("401".to_owned()).or_insert(Response {
            description: "Unauthenticated".to_owned(),
            content: None,
        });
        self
    }

    /// A 403 response, for an operation the caller may not be allowed to
    /// perform. Only added when the operation does not already document a
    /// 403 response.
    pub fn forbidden_response(mut self) -> Self {
        self.responses.entry("403".to_owned()).or_insert(Response {
            description: "Forbidden".to_owned(),
            content: None,
        });
        self
    }

    /// A 404 response, for an operation that looks a resource up by id.
    /// Only added when the operation does not already document a 404
    /// response.
    pub fn not_found_response(mut self) -> Self {
        self.responses.entry("404".to_owned()).or_insert(Response {
            description: "Not found".to_owned(),
            content: None,
        });
        self
    }

    /// One response whose JSON body is described by a `schemars` type.
    pub fn responds<T: schemars::JsonSchema>(
        mut self,
        status: u16,
        description: impl Into<String>,
    ) -> Self {
        self.responses.insert(
            status.to_string(),
            Response {
                description: description.into(),
                content: Some(BTreeMap::from([(
                    "application/json".to_owned(),
                    MediaType {
                        schema: crate::schema::schema_for::<T>(),
                    },
                )])),
            },
        );
        self
    }

    /// Require the `bearerAuth` security scheme for this operation.
    pub fn requires_bearer_auth(self) -> Self {
        self.requires_security_scheme("bearerAuth")
    }

    /// Require the named security scheme for this operation, with no
    /// scopes. The scheme itself must exist in the document's components:
    /// `bearerAuth` is added by the `SCRAMBLE_BEARER_AUTH` setting or by
    /// a route behind the framework's `Authenticate` middleware.
    pub fn requires_security_scheme(mut self, scheme: &str) -> Self {
        self.security = vec![BTreeMap::from([(scheme.to_owned(), Vec::<String>::new())])];
        self
    }

    /// One query parameter per field of a `schemars` struct: each property
    /// of the struct becomes a query parameter, required when the struct
    /// lists it as required, with the property's description and schema.
    /// A type that is not a struct with properties adds nothing.
    pub fn query_params<T: schemars::JsonSchema>(mut self) -> Self {
        let schema = crate::schema::inline_schema_refs(&crate::schema::schema_for::<T>());
        let Some(properties) = schema.get("properties").and_then(Value::as_object) else {
            return self;
        };
        let required: Vec<&str> = schema
            .get("required")
            .and_then(Value::as_array)
            .map(|items| items.iter().filter_map(Value::as_str).collect())
            .unwrap_or_default();
        for (name, property) in properties {
            let parameter = Parameter {
                name: name.clone(),
                location: "query".to_owned(),
                required: required.iter().any(|field| field == name),
                description: property
                    .get("description")
                    .and_then(Value::as_str)
                    .map(str::to_owned),
                schema: property.clone(),
            };
            if let Some(existing) = self
                .parameters
                .iter_mut()
                .find(|p| p.name == parameter.name && p.location == parameter.location)
            {
                *existing = parameter;
            } else {
                self.parameters.push(parameter);
            }
        }
        self
    }
}

/// One operation parameter.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Parameter {
    pub name: String,
    #[serde(rename = "in")]
    pub location: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub required: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    pub schema: Value,
}

impl Parameter {
    /// A path parameter, always required, of type string.
    pub fn path(name: &str) -> Self {
        Self {
            name: name.to_owned(),
            location: "path".to_owned(),
            required: true,
            description: None,
            schema: serde_json::json!({ "type": "string" }),
        }
    }

    /// A query parameter whose schema comes from a `schemars` type.
    pub fn query<T: schemars::JsonSchema>(name: &str) -> Self {
        Self {
            name: name.to_owned(),
            location: "query".to_owned(),
            required: false,
            description: None,
            schema: crate::schema::schema_for::<T>(),
        }
    }

    /// A header parameter, of type string, not required.
    pub fn header(name: &str) -> Self {
        Self {
            name: name.to_owned(),
            location: "header".to_owned(),
            required: false,
            description: None,
            schema: serde_json::json!({ "type": "string" }),
        }
    }

    /// A cookie parameter, of type string, not required.
    pub fn cookie(name: &str) -> Self {
        Self {
            name: name.to_owned(),
            location: "cookie".to_owned(),
            required: false,
            description: None,
            schema: serde_json::json!({ "type": "string" }),
        }
    }

    pub fn description(mut self, description: impl Into<String>) -> Self {
        self.description = Some(description.into());
        self
    }

    pub fn required(mut self) -> Self {
        self.required = true;
        self
    }
}

/// An operation's request body.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RequestBody {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub required: bool,
    pub content: BTreeMap<String, MediaType>,
}

/// One response.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Response {
    pub description: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub content: Option<BTreeMap<String, MediaType>>,
}

/// One media type entry: just its schema.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MediaType {
    pub schema: Value,
}

#[cfg(test)]
mod tests {
    use super::*;
    use schemars::JsonSchema;
    use serde::Serialize;

    #[derive(Serialize, JsonSchema)]
    struct Filters {
        /// The page number.
        page: u32,
        query: Option<String>,
    }

    #[derive(Serialize, JsonSchema)]
    struct Inner {
        value: String,
    }

    #[derive(Serialize, JsonSchema)]
    struct Outer {
        inner: Inner,
        count: i64,
    }

    #[derive(Serialize, JsonSchema)]
    struct Recursive {
        next: Option<Box<Recursive>>,
    }

    #[test]
    fn query_params_expand_a_struct_into_parameters() {
        let operation = Operation::new().query_params::<Filters>();

        assert_eq!(operation.parameters.len(), 2);
        let page = operation
            .parameters
            .iter()
            .find(|p| p.name == "page")
            .unwrap();
        assert_eq!(page.location, "query");
        assert!(page.required);
        assert_eq!(page.description.as_deref(), Some("The page number."));
        assert_eq!(page.schema["type"], "integer");
        let query = operation
            .parameters
            .iter()
            .find(|p| p.name == "query")
            .unwrap();
        assert!(!query.required);
    }

    #[test]
    fn query_params_inline_nested_types_without_leaving_refs() {
        let operation = Operation::new().query_params::<Outer>();
        let json = serde_json::to_value(&operation).unwrap();

        assert!(!json.to_string().contains("#/$defs/"));
        let inner = operation
            .parameters
            .iter()
            .find(|p| p.name == "inner")
            .unwrap();
        assert_eq!(inner.schema["type"], "object");
        assert_eq!(inner.schema["properties"]["value"]["type"], "string");
    }

    #[test]
    fn query_params_terminate_on_a_recursive_type() {
        let operation = Operation::new().query_params::<Recursive>();
        let json = serde_json::to_value(&operation).unwrap();

        assert!(!json.to_string().contains("#/$defs/"));
        assert_eq!(operation.parameters.len(), 1);
    }

    #[test]
    fn query_params_ignore_a_non_struct_type() {
        let operation = Operation::new().query_params::<String>();
        assert!(operation.parameters.is_empty());
    }

    #[test]
    fn optional_request_body_is_not_required() {
        let operation = Operation::new().request_body_optional::<Filters>();
        assert!(!operation.request_body.as_ref().unwrap().required);
        let operation = Operation::new().request_body::<Filters>();
        assert!(operation.request_body.as_ref().unwrap().required);
    }

    #[test]
    fn error_response_helpers_do_not_overwrite_explicit_ones() {
        let operation = Operation::new()
            .response(422, "Custom validation failure")
            .validation_error_response()
            .unauthorized_response()
            .forbidden_response()
            .not_found_response();

        assert_eq!(
            operation.responses["422"].description,
            "Custom validation failure"
        );
        assert!(operation.responses["422"].content.is_none());
        assert_eq!(operation.responses["401"].description, "Unauthenticated");
        assert_eq!(operation.responses["403"].description, "Forbidden");
        assert_eq!(operation.responses["404"].description, "Not found");
    }

    #[test]
    fn validation_error_response_documents_the_laravel_shape() {
        let operation = Operation::new().validation_error_response();
        let schema =
            &operation.responses["422"].content.as_ref().unwrap()["application/json"].schema;

        assert_eq!(schema["properties"]["message"]["type"], "string");
        assert_eq!(schema["properties"]["errors"]["type"], "object");
        assert_eq!(
            schema["properties"]["errors"]["additionalProperties"]["items"]["type"],
            "string"
        );
    }

    #[test]
    fn header_and_cookie_parameters_are_not_required() {
        assert_eq!(Parameter::header("X-Trace").location, "header");
        assert!(!Parameter::header("X-Trace").required);
        assert_eq!(Parameter::cookie("session").location, "cookie");
        assert!(!Parameter::cookie("session").required);
    }
}
