//! JSON Schema generation from Rust types, via `schemars`.
//!
//! OpenAPI 3.1 is JSON Schema, so a `schemars`-derived schema slots
//! straight into the document. Two cleanups happen here and in the
//! generator: the `$schema` key (a JSON Schema draft marker, not an
//! OpenAPI field) is dropped, and `$defs` are hoisted into the document's
//! `components.schemas` by [`crate::generator::normalize`].

use serde_json::Value;

/// The JSON Schema for `T`, as a value, without the `$schema` marker.
///
/// Nested types land in a `$defs` object inside the returned value; the
/// generator hoists those into `components.schemas` and rewrites their
/// `#/$defs/…` references.
pub fn schema_for<T: schemars::JsonSchema>() -> Value {
    let schema = schemars::schema_for!(T);
    let mut value = serde_json::to_value(schema).expect("a schemars schema always serializes");
    if let Value::Object(map) = &mut value {
        map.remove("$schema");
    }
    value
}

/// A copy of a `schemars` schema with every `#/$defs/Name` reference
/// replaced by the referenced definition, inlined. The `$defs` object
/// itself is dropped. Use it where a schema is embedded somewhere the
/// generator's `$defs` hoisting cannot reach, such as one query parameter
/// taken out of a struct schema.
///
/// A definition that references itself (a recursive type) inlines to an
/// empty schema `{}` at the point of the cycle, instead of recursing
/// forever: a query parameter cannot describe an infinitely nested value.
pub fn inline_schema_refs(schema: &Value) -> Value {
    let defs = schema
        .get("$defs")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    let mut expanding: Vec<String> = Vec::new();
    inline_value(schema, &defs, &mut expanding, 0)
}

fn inline_value(
    value: &Value,
    defs: &serde_json::Map<String, Value>,
    expanding: &mut Vec<String>,
    depth: usize,
) -> Value {
    // A schema nested deeper than this is not a query parameter; stop
    // instead of overflowing the stack on hostile or generated input.
    if depth > 100 {
        return serde_json::json!({});
    }
    match value {
        Value::Object(map) => {
            if let Some(Value::String(reference)) = map.get("$ref") {
                if let Some(name) = reference.strip_prefix("#/$defs/") {
                    if expanding.iter().any(|open| open == name) {
                        return serde_json::json!({});
                    }
                    if let Some(definition) = defs.get(name) {
                        expanding.push(name.to_owned());
                        let inlined = inline_value(definition, defs, expanding, depth + 1);
                        expanding.pop();
                        return inlined;
                    }
                }
            }
            let mut inlined = serde_json::Map::with_capacity(map.len());
            for (key, child) in map {
                if key != "$defs" {
                    inlined.insert(key.clone(), inline_value(child, defs, expanding, depth + 1));
                }
            }
            Value::Object(inlined)
        }
        Value::Array(items) => Value::Array(
            items
                .iter()
                .map(|child| inline_value(child, defs, expanding, depth + 1))
                .collect(),
        ),
        other => other.clone(),
    }
}
