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

    /// A non-finite bound fails closed instead of serializing to
    /// `null` (what `json!(f64::NAN)` produces) and silently
    /// dropping the bound: `minimum(NaN)` / `minimum(inf)` become
    /// the largest finite bound, `maximum(NaN)` / `maximum(-inf)`
    /// the smallest, so no ordinary value passes. The open-ended
    /// infinities clamp to the same finite extremes.
    pub fn minimum(mut self, min: f64) -> Self {
        let min = if min.is_nan() || min == f64::INFINITY {
            f64::MAX
        } else if min == f64::NEG_INFINITY {
            f64::MIN
        } else {
            min
        };
        self.set("minimum", json!(min));
        self
    }

    pub fn maximum(mut self, max: f64) -> Self {
        let max = if max.is_nan() || max == f64::NEG_INFINITY {
            f64::MIN
        } else if max == f64::INFINITY {
            f64::MAX
        } else {
            max
        };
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

/// Fail closed on malformed shapes of the supported keywords,
/// wherever they sit in the schema — including a property the
/// caller did not send. A non-array `enum`/`required`, a
/// non-object `properties`, `additionalProperties: "false"` or
/// `0`, and non-numeric or negative bounds used to be read past
/// (`and_then(..)` yielding `None`), waving values through a
/// schema that meant to restrict them. Returns false (with one
/// error pushed) when the schema itself is broken.
fn validate_schema_shape(
    schema: &Map<String, Value>,
    path: &str,
    depth: usize,
    errors: &mut Vec<String>,
) -> bool {
    if depth > MAX_VALIDATE_DEPTH {
        errors.push(format!("{path} has an invalid schema"));
        return false;
    }
    let bad = |errors: &mut Vec<String>| {
        errors.push(format!("{path} has an invalid schema"));
        false
    };
    if let Some(kind) = schema.get("type") {
        let known = |name: &str| {
            matches!(
                name,
                "object" | "array" | "string" | "integer" | "number" | "boolean" | "null"
            )
        };
        let valid = match kind {
            Value::String(name) => known(name),
            Value::Array(names) => {
                !names.is_empty() && names.iter().all(|name| name.as_str().is_some_and(known))
            }
            _ => false,
        };
        if !valid {
            return bad(errors);
        }
    }
    if let Some(allowed) = schema.get("enum") {
        if !allowed.as_array().is_some_and(|values| !values.is_empty()) {
            return bad(errors);
        }
    }
    if let Some(required) = schema.get("required") {
        let valid = required
            .as_array()
            .is_some_and(|names| names.iter().all(|name| name.is_string()));
        if !valid {
            return bad(errors);
        }
    }
    for key in ["minimum", "maximum", "exclusiveMinimum", "exclusiveMaximum"] {
        if let Some(bound) = schema.get(key) {
            // JSON numbers are finite by construction; a string,
            // null (a serialized NaN), bool, or array is malformed.
            if !bound.as_f64().is_some_and(|number| number.is_finite()) {
                return bad(errors);
            }
        }
    }
    for key in [
        "minLength",
        "maxLength",
        "minItems",
        "maxItems",
        "minProperties",
        "maxProperties",
    ] {
        if let Some(bound) = schema.get(key) {
            if bound.as_u64().is_none() {
                return bad(errors);
            }
        }
    }
    // Nested schemas: each must itself be a boolean or an object
    // with a valid shape, even if this call never reaches it.
    let mut nested: Vec<&Value> = Vec::new();
    if let Some(properties) = schema.get("properties") {
        let Some(properties) = properties.as_object() else {
            return bad(errors);
        };
        nested.extend(properties.values());
    }
    if let Some(items) = schema.get("items") {
        nested.push(items);
    }
    if let Some(additional) = schema.get("additionalProperties") {
        nested.push(additional);
    }
    for child in nested {
        match child {
            Value::Bool(_) => {}
            Value::Object(child) => {
                if !validate_schema_shape(child, path, depth + 1, errors) {
                    return false;
                }
            }
            _ => return bad(errors),
        }
    }
    true
}

/// Exact numeric comparison without f64 rounding: integers
/// compare as i128 whenever both sides are integers (or integral
/// floats inside i128 range), so `9007199254740992` does not
/// satisfy `minimum: 9007199254740993` just because both round
/// to the same f64. Returns the ordering of `value` vs `bound`.
fn compare_number(value: &Value, bound: &Value) -> Option<std::cmp::Ordering> {
    fn exact(number: &Value) -> Option<i128> {
        if let Some(int) = number.as_i64() {
            return Some(i128::from(int));
        }
        if let Some(int) = number.as_u64() {
            return Some(i128::from(int));
        }
        let float = number.as_f64()?;
        // 2^127 is the first f64 outside i128; integral floats
        // below it convert exactly, the rest stay f64-compared.
        if float.is_finite() && float.fract() == 0.0 && float.abs() < 1.701_411_834_604_692_3e38 {
            Some(float as i128)
        } else {
            None
        }
    }
    if let (Some(value), Some(bound)) = (exact(value), exact(bound)) {
        return Some(value.cmp(&bound));
    }
    value.as_f64()?.partial_cmp(&bound.as_f64()?)
}

fn values_equal(candidate: &Value, value: &Value) -> bool {
    candidate == value
        || (candidate.is_number()
            && value.is_number()
            && compare_number(value, candidate) == Some(std::cmp::Ordering::Equal))
}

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
    // A boolean schema: `true` allows anything, `false` nothing.
    // Anything else that is not an object is a broken schema and
    // must fail closed, never wave the value through.
    let Some(schema) = schema.as_object() else {
        match schema {
            Value::Bool(true) => {}
            Value::Bool(false) => errors.push(format!("{path} is not allowed")),
            _ => errors.push(format!("{path} has an invalid schema")),
        }
        return;
    };

    if !validate_schema_shape(schema, path, depth, errors) {
        return;
    }
    if let Some(allowed) = schema.get("enum").and_then(Value::as_array) {
        if !allowed
            .iter()
            .any(|candidate| values_equal(candidate, value))
        {
            errors.push(format!("{path} is not one of the allowed values"));
            return;
        }
    }

    // `type` may name several kinds (`["string", "null"]`): the
    // value must match one of them, with that kind's bounds. An
    // unknown or malformed type fails closed.
    if let Some(types) = schema.get("type").and_then(Value::as_array) {
        let mut matched = false;
        for kind in types {
            let mut probe = Vec::new();
            let mut single = schema.clone();
            single.insert("type".to_owned(), kind.clone());
            validate_value(&Value::Object(single), value, path, depth, &mut probe);
            if probe.is_empty() {
                matched = true;
                break;
            }
        }
        if !matched {
            errors.push(format!("{path} does not match any allowed type"));
        }
        return;
    }

    let Some(kind) = schema.get("type").and_then(Value::as_str) else {
        if schema.contains_key("type") {
            errors.push(format!("{path} has an invalid schema type"));
            return;
        }
        // No type, but object/array keywords still bind: a schema
        // that restricts properties must not be bypassed by
        // omitting `type`.
        if schema.contains_key("properties")
            || schema.contains_key("required")
            || schema.contains_key("additionalProperties")
        {
            match value.as_object() {
                Some(object) => validate_object(schema, object, path, depth, errors),
                None => errors.push(format!("{path} must be an object")),
            }
        } else if schema.contains_key("items")
            || schema.contains_key("minItems")
            || schema.contains_key("maxItems")
        {
            match value.as_array() {
                Some(items) => {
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
                None => errors.push(format!("{path} must be an array")),
            }
        } else if value.is_number()
            && (schema.contains_key("minimum")
                || schema.contains_key("maximum")
                || schema.contains_key("exclusiveMinimum")
                || schema.contains_key("exclusiveMaximum"))
        {
            // Bounds without a `type` still bind numbers.
            check_number(schema, value, path, errors);
        } else if let Some(text) = value.as_str() {
            if schema.contains_key("minLength") || schema.contains_key("maxLength") {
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
        }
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
        "null" => {
            if !value.is_null() {
                errors.push(format!("{path} must be null"));
            }
        }
        _ => {
            errors.push(format!("{path} has an unknown schema type"));
        }
    }
}

fn validate_object(
    schema: &Map<String, Value>,
    object: &Map<String, Value>,
    path: &str,
    depth: usize,
    errors: &mut Vec<String>,
) {
    check_bounds(
        schema,
        "minProperties",
        "maxProperties",
        object.len(),
        path,
        "properties",
        errors,
    );
    let properties = schema.get("properties").and_then(Value::as_object);
    if let Some(required) = schema.get("required").and_then(Value::as_array) {
        for name in required.iter().filter_map(Value::as_str) {
            if !object.contains_key(name) {
                errors.push(format!("{path}.{name} is required"));
            }
        }
    }
    let additional = schema.get("additionalProperties");
    let additional_allowed = additional.and_then(Value::as_bool).unwrap_or(true);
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
            None if additional.is_some_and(|extra| extra.is_object() || extra.is_boolean()) => {
                if let Some(extra) = additional {
                    validate_value(extra, value, &format!("{path}.{name}"), depth + 1, errors);
                }
            }
            None if !additional_allowed => {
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
    use std::cmp::Ordering;
    let Some(number) = value.as_f64() else {
        errors.push(format!("{path} must be a number"));
        return;
    };
    if !number.is_finite() {
        errors.push(format!("{path} must be a finite number"));
        return;
    }
    for (key, exclusive) in [
        ("minimum", false),
        ("exclusiveMinimum", true),
        ("maximum", false),
        ("exclusiveMaximum", true),
    ] {
        let Some(bound) = schema.get(key) else {
            continue;
        };
        let Some(ordering) = compare_number(value, bound) else {
            // Malformed bound (string, null, bool): fail closed.
            errors.push(format!("{path} has an invalid schema"));
            return;
        };
        let is_minimum = key.contains("inimum");
        let violated = if is_minimum {
            ordering == Ordering::Less || (exclusive && ordering == Ordering::Equal)
        } else {
            ordering == Ordering::Greater || (exclusive && ordering == Ordering::Equal)
        };
        if violated {
            let bound = bound.as_f64().unwrap_or_default();
            if is_minimum {
                errors.push(format!("{path} must be at least {bound}"));
            } else {
                errors.push(format!("{path} must be at most {bound}"));
            }
        }
    }
}
