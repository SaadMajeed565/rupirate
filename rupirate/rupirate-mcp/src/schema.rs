//! Tool input schemas: declared once, shown to clients, enforced
//! on every call.
//!
//! [`InputSchema`] is a small builder for the JSON Schema subset
//! MCP tools use in practice. The same schema is advertised in
//! `tools/list` and validated server-side before your handler
//! runs, so a caller cannot smuggle oversized strings, out-of-range
//! numbers, unexpected properties, or deeply nested values past a
//! schema that only existed as documentation.
//!
//! Supported keywords: `type` (object, array, string, integer,
//! number, boolean), `properties`, `required`,
//! `additionalProperties` (boolean), `items`, `enum`, `minimum`,
//! `maximum`, `minLength`, `maxLength`, `minItems`, `maxItems`,
//! and `description`. A schema using other keywords still
//! advertises them to clients, but only the supported subset is
//! enforced; your handler must check the rest. Validation errors
//! name the field path, never the submitted value.

use serde_json::{json, Map, Value};

use crate::error::McpError;

/// A JSON Schema for one tool's arguments, always an object at the
/// top level, as MCP requires.
#[derive(Debug, Clone, PartialEq)]
pub struct InputSchema {
    schema: Value,
}

impl Default for InputSchema {
    fn default() -> Self {
        Self::object()
    }
}

impl InputSchema {
    /// An object schema that accepts no properties. Add fields
    /// with [`InputSchema::property`] and
    /// [`InputSchema::required`].
    pub fn object() -> Self {
        Self {
            schema: json!({
                "type": "object",
                "properties": {},
                "additionalProperties": false,
            }),
        }
    }

    /// Wrap a hand-written JSON Schema. It must be an object
    /// schema; anything else is rejected so `tools/list` never
    /// advertises a shape MCP clients cannot use.
    pub fn from_json(schema: Value) -> Result<Self, McpError> {
        let object = schema
            .as_object()
            .ok_or_else(|| McpError::invalid("input schema must be a JSON object"))?;
        match object.get("type").and_then(Value::as_str) {
            Some("object") | None => {}
            _ => return Err(McpError::invalid("input schema type must be \"object\"")),
        }
        if let Some(properties) = object.get("properties") {
            if !properties.is_object() {
                return Err(McpError::invalid(
                    "input schema properties must be an object",
                ));
            }
        }
        if let Some(required) = object.get("required") {
            let valid = required
                .as_array()
                .map(|items| items.iter().all(|item| item.is_string()))
                .unwrap_or(false);
            if !valid {
                return Err(McpError::invalid(
                    "input schema required must be an array of strings",
                ));
            }
        }
        if serde_json::to_string(&schema)
            .map(|s| s.len())
            .unwrap_or(usize::MAX)
            > 64 * 1024
        {
            return Err(McpError::invalid("input schema is larger than 64 KiB"));
        }
        Ok(Self { schema })
    }

    /// Add an optional property.
    pub fn property(mut self, name: &str, schema: Property) -> Self {
        self.insert_property(name, schema, false);
        self
    }

    /// Add a required property.
    pub fn required(mut self, name: &str, schema: Property) -> Self {
        self.insert_property(name, schema, true);
        self
    }

    fn insert_property(&mut self, name: &str, schema: Property, required: bool) {
        let root = self.schema.as_object_mut().expect("object schema");
        root.entry("properties")
            .or_insert_with(|| json!({}))
            .as_object_mut()
            .expect("properties object")
            .insert(name.to_owned(), schema.schema);
        if required {
            let list = root
                .entry("required")
                .or_insert_with(|| json!([]))
                .as_array_mut()
                .expect("required array");
            if !list.iter().any(|v| v.as_str() == Some(name)) {
                list.push(json!(name));
            }
        }
    }

    /// Allow properties the schema does not declare. Off by
    /// default: an unexpected property is usually a caller probing
    /// for a field your handler might read.
    pub fn allow_additional_properties(mut self, allow: bool) -> Self {
        self.schema
            .as_object_mut()
            .expect("object schema")
            .insert("additionalProperties".to_owned(), json!(allow));
        self
    }

    /// The schema as advertised to clients.
    pub fn to_json(&self) -> Value {
        self.schema.clone()
    }

    /// Validate arguments against the supported subset. Returns
    /// field-path messages safe to show the caller.
    pub fn validate(&self, arguments: &Value) -> Result<(), Vec<String>> {
        let mut errors = Vec::new();
        validate_value(&self.schema, arguments, "arguments", 0, &mut errors);
        if errors.is_empty() {
            Ok(())
        } else {
            errors.truncate(16);
            Err(errors)
        }
    }
}

/// One property's schema, built by type.
#[derive(Debug, Clone, PartialEq)]
pub struct Property {
    schema: Value,
}

impl Property {
    fn new(schema: Value) -> Self {
        Self { schema }
    }

    /// A string, bounded to 4096 characters unless you say
    /// otherwise with [`Property::max_length`].
    pub fn string() -> Self {
        Self::new(json!({"type": "string", "maxLength": 4096}))
    }

    pub fn integer() -> Self {
        Self::new(json!({"type": "integer"}))
    }

    pub fn number() -> Self {
        Self::new(json!({"type": "number"}))
    }

    pub fn boolean() -> Self {
        Self::new(json!({"type": "boolean"}))
    }

    /// An array of `items`, bounded to 256 entries by default.
    pub fn array(items: Property) -> Self {
        Self::new(json!({"type": "array", "items": items.schema, "maxItems": 256}))
    }

    /// A nested object built from an [`InputSchema`].
    pub fn object(schema: InputSchema) -> Self {
        Self::new(schema.schema)
    }

    /// A string restricted to the given values.
    pub fn enumeration(values: impl IntoIterator<Item = impl Into<String>>) -> Self {
        let values: Vec<Value> = values.into_iter().map(|v| json!(v.into())).collect();
        Self::new(json!({"type": "string", "enum": values}))
    }

    pub fn description(mut self, description: &str) -> Self {
        self.schema
            .as_object_mut()
            .expect("property object")
            .insert("description".to_owned(), json!(description));
        self
    }

    pub fn min_length(mut self, min: usize) -> Self {
        self.set("minLength", json!(min));
        self
    }

    pub fn max_length(mut self, max: usize) -> Self {
        self.set("maxLength", json!(max));
        self
    }

    pub fn minimum(mut self, min: f64) -> Self {
        self.set("minimum", json!(min));
        self
    }

    pub fn maximum(mut self, max: f64) -> Self {
        self.set("maximum", json!(max));
        self
    }

    pub fn min_items(mut self, min: usize) -> Self {
        self.set("minItems", json!(min));
        self
    }

    pub fn max_items(mut self, max: usize) -> Self {
        self.set("maxItems", json!(max));
        self
    }

    fn set(&mut self, key: &str, value: Value) {
        self.schema
            .as_object_mut()
            .expect("property object")
            .insert(key.to_owned(), value);
    }
}

const MAX_VALIDATE_DEPTH: usize = 32;

fn validate_value(
    schema: &Value,
    value: &Value,
    path: &str,
    depth: usize,
    errors: &mut Vec<String>,
) {
    if errors.len() >= 16 {
        return;
    }
    if depth > MAX_VALIDATE_DEPTH {
        errors.push(format!("{path} is nested too deeply"));
        return;
    }
    let Some(schema) = schema.as_object() else {
        return;
    };

    if let Some(allowed) = schema.get("enum").and_then(Value::as_array) {
        if !allowed.iter().any(|candidate| candidate == value) {
            errors.push(format!("{path} is not one of the allowed values"));
            return;
        }
    }

    let Some(kind) = schema.get("type").and_then(Value::as_str) else {
        return;
    };
    match kind {
        "object" => {
            let Some(object) = value.as_object() else {
                errors.push(format!("{path} must be an object"));
                return;
            };
            validate_object(schema, object, path, depth, errors);
        }
        "array" => {
            let Some(items) = value.as_array() else {
                errors.push(format!("{path} must be an array"));
                return;
            };
            check_bounds(
                schema,
                "minItems",
                "maxItems",
                items.len(),
                path,
                "items",
                errors,
            );
            if let Some(item_schema) = schema.get("items") {
                for (index, item) in items.iter().enumerate() {
                    validate_value(
                        item_schema,
                        item,
                        &format!("{path}[{index}]"),
                        depth + 1,
                        errors,
                    );
                }
            }
        }
        "string" => {
            let Some(text) = value.as_str() else {
                errors.push(format!("{path} must be a string"));
                return;
            };
            check_bounds(
                schema,
                "minLength",
                "maxLength",
                text.chars().count(),
                path,
                "characters",
                errors,
            );
        }
        "integer" => {
            if value.as_i64().is_none() && value.as_u64().is_none() {
                errors.push(format!("{path} must be an integer"));
                return;
            }
            check_number(schema, value, path, errors);
        }
        "number" => {
            if !value.is_number() {
                errors.push(format!("{path} must be a number"));
                return;
            }
            check_number(schema, value, path, errors);
        }
        "boolean" => {
            if !value.is_boolean() {
                errors.push(format!("{path} must be a boolean"));
            }
        }
        "null" if !value.is_null() => {
            errors.push(format!("{path} must be null"));
        }
        _ => {}
    }
}

fn validate_object(
    schema: &Map<String, Value>,
    object: &Map<String, Value>,
    path: &str,
    depth: usize,
    errors: &mut Vec<String>,
) {
    let properties = schema.get("properties").and_then(Value::as_object);
    if let Some(required) = schema.get("required").and_then(Value::as_array) {
        for name in required.iter().filter_map(Value::as_str) {
            if !object.contains_key(name) {
                errors.push(format!("{path}.{name} is required"));
            }
        }
    }
    let additional = schema
        .get("additionalProperties")
        .and_then(Value::as_bool)
        .unwrap_or(true);
    for (name, value) in object {
        match properties.and_then(|props| props.get(name)) {
            Some(property_schema) => {
                validate_value(
                    property_schema,
                    value,
                    &format!("{path}.{name}"),
                    depth + 1,
                    errors,
                );
            }
            None if !additional => {
                // Name the field only when it is short and plain;
                // a hostile key is not echoed back at length.
                if name.len() <= 64 && name.chars().all(|c| !c.is_control()) {
                    errors.push(format!("{path}.{name} is not an allowed property"));
                } else {
                    errors.push(format!("{path} has a property that is not allowed"));
                }
            }
            None => {}
        }
    }
}

fn check_bounds(
    schema: &Map<String, Value>,
    min_key: &str,
    max_key: &str,
    actual: usize,
    path: &str,
    unit: &str,
    errors: &mut Vec<String>,
) {
    if let Some(min) = schema.get(min_key).and_then(Value::as_u64) {
        if (actual as u64) < min {
            errors.push(format!("{path} must have at least {min} {unit}"));
        }
    }
    if let Some(max) = schema.get(max_key).and_then(Value::as_u64) {
        if (actual as u64) > max {
            errors.push(format!("{path} must have at most {max} {unit}"));
        }
    }
}

fn check_number(schema: &Map<String, Value>, value: &Value, path: &str, errors: &mut Vec<String>) {
    let Some(number) = value.as_f64() else {
        return;
    };
    if !number.is_finite() {
        errors.push(format!("{path} must be a finite number"));
        return;
    }
    if let Some(min) = schema.get("minimum").and_then(Value::as_f64) {
        if number < min {
            errors.push(format!("{path} must be at least {min}"));
        }
    }
    if let Some(max) = schema.get("maximum").and_then(Value::as_f64) {
        if number > max {
            errors.push(format!("{path} must be at most {max}"));
        }
    }
}
